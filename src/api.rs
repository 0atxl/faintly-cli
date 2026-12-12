//! HTTP transport for the existing Faintly API.

use std::{fmt, time::Duration};

use serde::de::DeserializeOwned;
use ureq::{Agent, Body, http::Response};
use url::Url;

use crate::{
    model::{
        ApiErrorBody, CreatePasteRequest, CreatePasteResponse, GetPasteResponse, MAX_CONTENT_BYTES,
        PasteResponse, ValidationError,
    },
    target::{Target, is_slug},
};

/// The public Faintly service used unless the user selects a self-hosted server.
pub const DEFAULT_SERVER_URL: &str = "https://0xbin.app";

/// The versioned API prefix exposed by the Faintly backend.
pub const API_PREFIX: &str = "/api/v1";

pub const USER_AGENT: &str = concat!("faintly-cli/", env!("CARGO_PKG_VERSION"));

const MAX_JSON_RESPONSE_BYTES: usize = MAX_CONTENT_BYTES * 6 + (16 << 10);
const MAX_ERROR_RESPONSE_BYTES: usize = 16 << 10;
const MAX_RESPONSE_HEADER_BYTES: usize = 32 << 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClientTimeouts {
    pub global: Duration,
    pub connect: Duration,
    pub io: Duration,
}

impl Default for ClientTimeouts {
    fn default() -> Self {
        Self {
            global: Duration::from_secs(45),
            connect: Duration::from_secs(10),
            io: Duration::from_secs(30),
        }
    }
}

pub struct ApiClient {
    agent: Agent,
    origin: Url,
}

impl ApiClient {
    pub fn new(origin: Url) -> Result<Self, ClientError> {
        Self::with_timeouts(origin, ClientTimeouts::default())
    }

    pub fn for_target(target: &Target) -> Result<Self, ClientError> {
        Self::new(target.origin().clone())
    }

    pub fn with_timeouts(mut origin: Url, timeouts: ClientTimeouts) -> Result<Self, ClientError> {
        if !valid_origin(&origin) {
            return Err(ClientError::InvalidServer);
        }
        origin.set_path("/");

        let agent: Agent = Agent::config_builder()
            .http_status_as_error(false)
            .max_redirects(0)
            .user_agent(USER_AGENT)
            .accept("application/json")
            .max_response_header_size(MAX_RESPONSE_HEADER_BYTES)
            .timeout_global(Some(timeouts.global))
            .timeout_connect(Some(timeouts.connect))
            .timeout_send_request(Some(timeouts.io))
            .timeout_send_body(Some(timeouts.io))
            .timeout_recv_response(Some(timeouts.io))
            .timeout_recv_body(Some(timeouts.io))
            .build()
            .into();

        Ok(Self { agent, origin })
    }

    pub fn create(&self, request: &CreatePasteRequest) -> Result<CreatePasteResponse, ClientError> {
        request.validate()?;
        let url = self.endpoint("/pastes");
        let response = self
            .agent
            .post(url.as_str())
            .send_json(request)
            .map_err(map_transport)?;
        let created: CreatePasteResponse = decode_json_response(response, 201)?;
        if !is_slug(&created.slug)
            || Target::parse(&created.url)
                .map(|target| target.slug() != created.slug || target.fragment_key().is_some())
                .unwrap_or(true)
        {
            return Err(ClientError::InvalidResponse);
        }
        Ok(created)
    }

    pub fn retrieve(&self, slug: &str) -> Result<GetPasteResponse, ClientError> {
        let url = self.paste_endpoint(slug, "")?;
        let response = self.agent.get(url.as_str()).call().map_err(map_transport)?;
        let paste: GetPasteResponse = decode_json_response(response, 200)?;
        paste.validate().map_err(|_| ClientError::InvalidResponse)?;
        Ok(paste)
    }

    pub fn raw(&self, slug: &str) -> Result<String, ClientError> {
        let url = self.paste_endpoint(slug, "/raw")?;
        let response = self
            .agent
            .get(url.as_str())
            .header("Accept", "text/plain")
            .call()
            .map_err(map_transport)?;
        decode_raw_response(response)
    }

    pub fn consume(&self, slug: &str) -> Result<PasteResponse, ClientError> {
        let url = self.paste_endpoint(slug, "/consume")?;
        let response = self
            .agent
            .post(url.as_str())
            .send_empty()
            .map_err(map_transport)?;
        let paste: PasteResponse = decode_json_response(response, 200)?;
        paste.validate().map_err(|_| ClientError::InvalidResponse)?;
        Ok(paste)
    }

    fn paste_endpoint(&self, slug: &str, suffix: &str) -> Result<Url, ClientError> {
        if !is_slug(slug) {
            return Err(ClientError::InvalidSlug);
        }
        Ok(self.endpoint(&format!("/pastes/{slug}{suffix}")))
    }

    fn endpoint(&self, path: &str) -> Url {
        let mut url = self.origin.clone();
        url.set_path(&format!("{API_PREFIX}{path}"));
        url
    }
}

impl fmt::Debug for ApiClient {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ApiClient")
            .field("origin", &self.origin)
            .finish_non_exhaustive()
    }
}

fn valid_origin(origin: &Url) -> bool {
    matches!(origin.scheme(), "http" | "https")
        && origin.host().is_some()
        && origin.username().is_empty()
        && origin.password().is_none()
        && origin.query().is_none()
        && origin.fragment().is_none()
        && matches!(origin.path(), "" | "/")
}

fn decode_json_response<T: DeserializeOwned>(
    mut response: Response<Body>,
    expected_status: u16,
) -> Result<T, ClientError> {
    let status = response.status().as_u16();
    if (300..400).contains(&status) {
        return Err(ClientError::Redirect(status));
    }
    if status != expected_status {
        return decode_api_error(response);
    }
    expect_content_type(&response, "application/json")?;
    let body = read_bounded(&mut response, MAX_JSON_RESPONSE_BYTES)?;
    serde_json::from_slice(&body).map_err(|_| ClientError::InvalidResponse)
}

fn decode_raw_response(mut response: Response<Body>) -> Result<String, ClientError> {
    let status = response.status().as_u16();
    if (300..400).contains(&status) {
        return Err(ClientError::Redirect(status));
    }
    if status != 200 {
        return decode_api_error(response);
    }
    expect_content_type(&response, "text/plain")?;
    let body = read_bounded(&mut response, MAX_CONTENT_BYTES)?;
    String::from_utf8(body).map_err(|_| ClientError::InvalidResponse)
}

fn decode_api_error<T>(mut response: Response<Body>) -> Result<T, ClientError> {
    let status = response.status().as_u16();
    if !(400..600).contains(&status) {
        return Err(ClientError::UnexpectedStatus(status));
    }
    expect_content_type(&response, "application/json")?;
    let retry_after_seconds = response
        .headers()
        .get("retry-after")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse().ok());
    let body = read_bounded(&mut response, MAX_ERROR_RESPONSE_BYTES)?;
    let error: ApiErrorBody =
        serde_json::from_slice(&body).map_err(|_| ClientError::InvalidResponse)?;
    Err(ClientError::Api(ApiFailure {
        status,
        code: error.error.code,
        message: error.error.message,
        request_id: error.error.request_id,
        retry_after_seconds,
    }))
}

fn expect_content_type(
    response: &Response<Body>,
    expected: &'static str,
) -> Result<(), ClientError> {
    let matches = response
        .headers()
        .get("content-type")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .is_some_and(|value| value.trim().eq_ignore_ascii_case(expected));
    if !matches {
        return Err(ClientError::UnexpectedContentType { expected });
    }
    Ok(())
}

fn read_bounded(response: &mut Response<Body>, maximum: usize) -> Result<Vec<u8>, ClientError> {
    let body = response
        .body_mut()
        .with_config()
        .limit((maximum + 1) as u64)
        .read_to_vec()
        .map_err(|error| map_body_error(error, maximum))?;
    if body.len() > maximum {
        return Err(ClientError::ResponseTooLarge { maximum });
    }
    Ok(body)
}

fn map_transport(error: ureq::Error) -> ClientError {
    if matches!(error, ureq::Error::Timeout(_)) {
        ClientError::Timeout
    } else {
        ClientError::Transport
    }
}

fn map_body_error(error: ureq::Error, maximum: usize) -> ClientError {
    match error {
        ureq::Error::Timeout(_) => ClientError::Timeout,
        ureq::Error::BodyExceedsLimit(_) => ClientError::ResponseTooLarge { maximum },
        _ => ClientError::Transport,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiFailure {
    pub status: u16,
    pub code: String,
    pub message: String,
    pub request_id: String,
    pub retry_after_seconds: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ClientError {
    #[error("invalid Faintly server URL")]
    InvalidServer,
    #[error("invalid paste slug")]
    InvalidSlug,
    #[error(transparent)]
    Validation(#[from] ValidationError),
    #[error("request timed out")]
    Timeout,
    #[error("network request failed")]
    Transport,
    #[error("redirect response was refused (HTTP {0})")]
    Redirect(u16),
    #[error("Faintly API request failed")]
    Api(ApiFailure),
    #[error("unexpected HTTP status {0}")]
    UnexpectedStatus(u16),
    #[error("unexpected response content type; expected {expected}")]
    UnexpectedContentType { expected: &'static str },
    #[error("response exceeded {maximum} bytes")]
    ResponseTooLarge { maximum: usize },
    #[error("invalid response from Faintly")]
    InvalidResponse,
}

#[cfg(test)]
mod tests {
    use std::{
        io::{Read, Write},
        net::{TcpListener, TcpStream},
        sync::{Arc, Mutex},
        thread::{self, JoinHandle},
        time::Duration,
    };

    use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
    use url::Url;

    use crate::{
        model::{
            CreatePasteRequest, Expiry, GetPasteResponse, MAX_CONTENT_BYTES, PlaintextPayload,
        },
        target::Target,
    };

    use super::{ApiClient, ApiFailure, ClientError, ClientTimeouts, USER_AGENT};

    const SLUG: &str = "radiantcolorfulpomeranian";

    #[derive(Debug)]
    struct CapturedRequest {
        method: String,
        path: String,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
    }

    impl CapturedRequest {
        fn header(&self, name: &str) -> Option<&str> {
            self.headers
                .iter()
                .find(|(key, _)| key.eq_ignore_ascii_case(name))
                .map(|(_, value)| value.as_str())
        }
    }

    struct ResponseSpec {
        status: u16,
        content_type: Option<&'static str>,
        headers: Vec<(&'static str, &'static str)>,
        body: Vec<u8>,
        delay: Duration,
    }

    impl ResponseSpec {
        fn json(status: u16, body: serde_json::Value) -> Self {
            Self {
                status,
                content_type: Some("application/json"),
                headers: Vec::new(),
                body: serde_json::to_vec(&body).unwrap(),
                delay: Duration::ZERO,
            }
        }

        fn text(body: impl Into<Vec<u8>>) -> Self {
            Self {
                status: 200,
                content_type: Some("text/plain; charset=utf-8"),
                headers: Vec::new(),
                body: body.into(),
                delay: Duration::ZERO,
            }
        }
    }

    struct TestServer {
        origin: Url,
        requests: Arc<Mutex<Vec<CapturedRequest>>>,
        handle: Option<JoinHandle<()>>,
    }

    impl TestServer {
        fn spawn(responses: Vec<ResponseSpec>) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let address = listener.local_addr().unwrap();
            let requests = Arc::new(Mutex::new(Vec::new()));
            let captured = Arc::clone(&requests);
            let handle = thread::spawn(move || {
                for response in responses {
                    let (mut stream, _) = listener.accept().unwrap();
                    let request = read_request(&mut stream);
                    captured.lock().unwrap().push(request);
                    thread::sleep(response.delay);
                    let _ = write_response(&mut stream, response);
                }
            });
            Self {
                origin: Url::parse(&format!("http://{address}/")).unwrap(),
                requests,
                handle: Some(handle),
            }
        }

        fn finish(mut self) -> Vec<CapturedRequest> {
            self.handle.take().unwrap().join().unwrap();
            Arc::try_unwrap(self.requests)
                .ok()
                .unwrap()
                .into_inner()
                .unwrap()
        }
    }

    fn read_request(stream: &mut TcpStream) -> CapturedRequest {
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let mut bytes = Vec::new();
        let header_end = loop {
            let mut chunk = [0_u8; 4096];
            let count = stream.read(&mut chunk).unwrap();
            assert!(count > 0, "client disconnected before sending headers");
            bytes.extend_from_slice(&chunk[..count]);
            if let Some(position) = bytes.windows(4).position(|part| part == b"\r\n\r\n") {
                break position + 4;
            }
        };

        let headers_text = std::str::from_utf8(&bytes[..header_end]).unwrap();
        let mut lines = headers_text.split("\r\n");
        let mut request_line = lines.next().unwrap().split_whitespace();
        let method = request_line.next().unwrap().to_owned();
        let path = request_line.next().unwrap().to_owned();
        let headers: Vec<_> = lines
            .filter_map(|line| line.split_once(':'))
            .map(|(name, value)| (name.trim().to_owned(), value.trim().to_owned()))
            .collect();
        let content_length = headers
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
            .and_then(|(_, value)| value.parse::<usize>().ok())
            .unwrap_or(0);

        while bytes.len() < header_end + content_length {
            let mut chunk = [0_u8; 4096];
            let count = stream.read(&mut chunk).unwrap();
            assert!(count > 0, "client disconnected before sending its body");
            bytes.extend_from_slice(&chunk[..count]);
        }

        CapturedRequest {
            method,
            path,
            headers,
            body: bytes[header_end..header_end + content_length].to_vec(),
        }
    }

    fn write_response(stream: &mut TcpStream, response: ResponseSpec) -> std::io::Result<()> {
        let reason = match response.status {
            200 => "OK",
            201 => "Created",
            302 => "Found",
            404 => "Not Found",
            429 => "Too Many Requests",
            500 => "Internal Server Error",
            _ => "Response",
        };
        write!(stream, "HTTP/1.1 {} {reason}\r\n", response.status)?;
        if let Some(content_type) = response.content_type {
            write!(stream, "Content-Type: {content_type}\r\n")?;
        }
        for (name, value) in response.headers {
            write!(stream, "{name}: {value}\r\n")?;
        }
        write!(
            stream,
            "Content-Length: {}\r\nConnection: close\r\n\r\n",
            response.body.len()
        )?;
        stream.write_all(&response.body)
    }

    fn created_response() -> serde_json::Value {
        serde_json::json!({
            "slug": SLUG,
            "url": format!("https://0xbin.app/{SLUG}"),
            "expires_at": "2026-07-29T12:00:00Z"
        })
    }

    fn paste_response() -> serde_json::Value {
        serde_json::json!({
            "slug": SLUG,
            "payload": {
                "version": 1,
                "title": "",
                "language": "text",
                "content": "hello"
            },
            "is_encrypted": false,
            "burn_after_read": false,
            "expires_at": "2026-07-29T12:00:00Z",
            "created_at": "2026-07-29T11:00:00Z"
        })
    }

    fn request() -> CreatePasteRequest {
        CreatePasteRequest::plaintext(
            PlaintextPayload::new("", "text", "hello"),
            Expiry::OneDay,
            false,
        )
    }

    #[test]
    fn calls_all_endpoints_without_leaking_fragment_keys() {
        let server = TestServer::spawn(vec![
            ResponseSpec::json(201, created_response()),
            ResponseSpec::json(200, paste_response()),
            ResponseSpec::text("hello"),
            ResponseSpec::json(200, paste_response()),
        ]);
        let key = URL_SAFE_NO_PAD.encode([9_u8; 32]);
        let target = Target::parse(&format!("{}{SLUG}#{key}", server.origin.as_str())).unwrap();
        let client = ApiClient::for_target(&target).unwrap();

        assert_eq!(client.create(&request()).unwrap().slug, SLUG);
        assert!(matches!(
            client.retrieve(target.slug()).unwrap(),
            GetPasteResponse::Paste(_)
        ));
        assert_eq!(client.raw(target.slug()).unwrap(), "hello");
        assert_eq!(client.consume(target.slug()).unwrap().slug, SLUG);

        let requests = server.finish();
        assert_eq!(
            requests
                .iter()
                .map(|request| (request.method.as_str(), request.path.as_str()))
                .collect::<Vec<_>>(),
            [
                ("POST", "/api/v1/pastes"),
                ("GET", "/api/v1/pastes/radiantcolorfulpomeranian"),
                ("GET", "/api/v1/pastes/radiantcolorfulpomeranian/raw"),
                ("POST", "/api/v1/pastes/radiantcolorfulpomeranian/consume"),
            ]
        );
        assert!(requests.iter().all(|request| !request.path.contains(&key)));
        assert!(
            requests
                .iter()
                .all(|request| request.header("user-agent") == Some(USER_AGENT))
        );
        assert!(
            requests[0]
                .header("content-type")
                .and_then(|value| value.split(';').next())
                .is_some_and(|value| value.eq_ignore_ascii_case("application/json"))
        );
        let create_body: serde_json::Value = serde_json::from_slice(&requests[0].body).unwrap();
        assert_eq!(create_body["mode"], "plaintext");
    }

    #[test]
    fn decodes_api_errors_and_retry_after_without_retrying() {
        let mut response = ResponseSpec::json(
            429,
            serde_json::json!({
                "error": {
                    "code": "rate_limited",
                    "message": "Too many requests",
                    "request_id": "request-42"
                }
            }),
        );
        response.headers.push(("Retry-After", "7"));
        let server = TestServer::spawn(vec![response]);
        let client = ApiClient::new(server.origin.clone()).unwrap();

        assert_eq!(
            client.consume(SLUG),
            Err(ClientError::Api(ApiFailure {
                status: 429,
                code: "rate_limited".into(),
                message: "Too many requests".into(),
                request_id: "request-42".into(),
                retry_after_seconds: Some(7),
            }))
        );
        assert_eq!(server.finish().len(), 1);
    }

    #[test]
    fn rejects_malformed_api_error_envelopes() {
        let server = TestServer::spawn(vec![ResponseSpec::json(
            404,
            serde_json::json!({"message": "not the stable error shape"}),
        )]);
        let client = ApiClient::new(server.origin.clone()).unwrap();

        assert_eq!(client.retrieve(SLUG), Err(ClientError::InvalidResponse));
        assert_eq!(server.finish().len(), 1);
    }

    #[test]
    fn rejects_redirects_without_following_them() {
        let response = ResponseSpec {
            status: 302,
            content_type: None,
            headers: vec![("Location", "http://127.0.0.1:9/should-not-run")],
            body: Vec::new(),
            delay: Duration::ZERO,
        };
        let server = TestServer::spawn(vec![response]);
        let client = ApiClient::new(server.origin.clone()).unwrap();

        assert_eq!(client.retrieve(SLUG), Err(ClientError::Redirect(302)));
        assert_eq!(server.finish().len(), 1);
    }

    #[test]
    fn rejects_wrong_content_type_and_oversized_bodies() {
        let wrong_type = ResponseSpec {
            status: 200,
            content_type: Some("text/plain"),
            headers: Vec::new(),
            body: serde_json::to_vec(&paste_response()).unwrap(),
            delay: Duration::ZERO,
        };
        let oversized = ResponseSpec::text(vec![b'x'; MAX_CONTENT_BYTES + 1]);
        let server = TestServer::spawn(vec![wrong_type, oversized]);
        let client = ApiClient::new(server.origin.clone()).unwrap();

        assert_eq!(
            client.retrieve(SLUG),
            Err(ClientError::UnexpectedContentType {
                expected: "application/json",
            })
        );
        assert_eq!(
            client.raw(SLUG),
            Err(ClientError::ResponseTooLarge {
                maximum: MAX_CONTENT_BYTES,
            })
        );
        assert_eq!(server.finish().len(), 2);
    }

    #[test]
    fn enforces_response_timeout() {
        let mut response = ResponseSpec::text("late");
        response.delay = Duration::from_millis(150);
        let server = TestServer::spawn(vec![response]);
        let timeouts = ClientTimeouts {
            global: Duration::from_millis(30),
            connect: Duration::from_millis(30),
            io: Duration::from_millis(30),
        };
        let client = ApiClient::with_timeouts(server.origin.clone(), timeouts).unwrap();

        assert_eq!(client.raw(SLUG), Err(ClientError::Timeout));
        assert_eq!(server.finish().len(), 1);
    }

    #[test]
    fn rejects_invalid_server_and_slug_before_network_io() {
        assert_eq!(
            ApiClient::new(Url::parse("https://user@0xbin.app/").unwrap()).unwrap_err(),
            ClientError::InvalidServer
        );

        let server = TestServer::spawn(Vec::new());
        let client = ApiClient::new(server.origin.clone()).unwrap();
        assert_eq!(
            client.retrieve("invalid-slug"),
            Err(ClientError::InvalidSlug)
        );
        assert!(server.finish().is_empty());
    }
}
