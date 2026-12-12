use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    process::{Command, Output, Stdio},
    thread::{self, JoinHandle},
};

use faintly_cli::{
    model::{Algorithm, CRYPTO_VERSION, CiphertextEnvelope},
    target::Target,
};
use serde_json::Value;

const SLUG: &str = "radiantcolorfulpomeranian";
const FIXED_KEY: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8";

#[derive(Debug)]
struct CapturedRequest {
    method: String,
    path: String,
}

struct ResponseSpec {
    status: u16,
    body: Vec<u8>,
}

struct TestServer {
    origin: String,
    handle: JoinHandle<Vec<CapturedRequest>>,
}

impl TestServer {
    fn spawn(responses: Vec<ResponseSpec>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let origin = format!("http://{}/", listener.local_addr().unwrap());
        let handle = thread::spawn(move || {
            let mut requests = Vec::new();
            for response in responses {
                let (mut stream, _) = listener.accept().unwrap();
                requests.push(read_request(&mut stream));
                let reason = match response.status {
                    200 => "OK",
                    404 => "Not Found",
                    _ => "Response",
                };
                write!(
                    stream,
                    "HTTP/1.1 {} {reason}\r\n\
                     Content-Type: application/json\r\n\
                     Content-Length: {}\r\n\
                     Connection: close\r\n\r\n",
                    response.status,
                    response.body.len()
                )
                .unwrap();
                stream.write_all(&response.body).unwrap();
            }
            requests
        });
        Self { origin, handle }
    }

    fn finish(self) -> Vec<CapturedRequest> {
        self.handle.join().unwrap()
    }
}

fn read_request(stream: &mut TcpStream) -> CapturedRequest {
    let mut bytes = Vec::new();
    let header_end = loop {
        let mut chunk = [0_u8; 4096];
        let count = stream.read(&mut chunk).unwrap();
        assert!(count > 0);
        bytes.extend_from_slice(&chunk[..count]);
        if let Some(position) = bytes.windows(4).position(|part| part == b"\r\n\r\n") {
            break position + 4;
        }
    };
    let headers = std::str::from_utf8(&bytes[..header_end]).unwrap();
    let mut request_line = headers.lines().next().unwrap().split_whitespace();
    CapturedRequest {
        method: request_line.next().unwrap().to_owned(),
        path: request_line.next().unwrap().to_owned(),
    }
}

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_faintly"))
        .args(args)
        .env_remove("FAINTLY_URL")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .unwrap()
}

fn json(status: u16, value: serde_json::Value) -> ResponseSpec {
    ResponseSpec {
        status,
        body: serde_json::to_vec(&value).unwrap(),
    }
}

fn burn_metadata(encrypted: bool) -> ResponseSpec {
    json(
        200,
        serde_json::json!({"burn_after_read": true, "is_encrypted": encrypted}),
    )
}

fn plaintext_paste(content: &str) -> serde_json::Value {
    serde_json::json!({
        "slug": SLUG,
        "payload": {"version": 1, "title": "", "language": "text", "content": content},
        "is_encrypted": false,
        "burn_after_read": true,
        "expires_at": "2026-07-29T12:00:00Z",
        "created_at": "2026-07-29T11:00:00Z"
    })
}

fn fixed_envelope() -> CiphertextEnvelope {
    CiphertextEnvelope {
        version: CRYPTO_VERSION,
        algorithm: Algorithm::A256Gcm,
        iv: "AAECAwQFBgcICQoL".into(),
        ciphertext: "PCCgfreWq3TjY626ncsMBPe64hbKWbvEroBwCT9FIt5gfsmJzqZ3uk6GD4Hp7kZMiyEUr3b0wLVR4093bMHPzJhZqha881v2JMr0jgcULWciCYGVgohq".into(),
    }
}

#[test]
fn consumes_a_plaintext_burn_paste_with_one_get_and_one_post() {
    let server = TestServer::spawn(vec![
        burn_metadata(false),
        json(200, plaintext_paste("revealed exactly once")),
    ]);
    let output = run(&["consume", SLUG, "--yes", "--server", &server.origin]);

    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"revealed exactly once");
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("destroyed")
    );
    assert_eq!(
        server
            .finish()
            .iter()
            .map(|request| (request.method.as_str(), request.path.as_str()))
            .collect::<Vec<_>>(),
        [
            ("GET", "/api/v1/pastes/radiantcolorfulpomeranian"),
            ("POST", "/api/v1/pastes/radiantcolorfulpomeranian/consume"),
        ]
    );
}

#[test]
fn consume_json_marks_the_paste_as_consumed() {
    let server = TestServer::spawn(vec![
        burn_metadata(false),
        json(200, plaintext_paste("revealed once")),
    ]);
    let output = run(&[
        "consume",
        SLUG,
        "--yes",
        "--json",
        "--server",
        &server.origin,
    ]);

    assert!(output.status.success(), "{output:?}");
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["version"], 1);
    assert_eq!(result["content"], "revealed once");
    assert_eq!(result["consumed"], true);
    assert_eq!(result["raw"], false);
    assert_eq!(server.finish().len(), 2);
}

#[test]
fn encrypted_consume_warns_and_decrypts_after_the_single_post() {
    let server = TestServer::spawn(vec![
        burn_metadata(true),
        json(
            200,
            serde_json::json!({
                "slug": SLUG,
                "envelope": fixed_envelope(),
                "is_encrypted": true,
                "crypto_version": 1,
                "burn_after_read": true,
                "expires_at": "2026-07-29T12:00:00Z",
                "created_at": "2026-07-29T11:00:00Z"
            }),
        ),
    ]);
    let target = format!("{}{SLUG}#{FIXED_KEY}", server.origin);
    let output = run(&["consume", &target, "--yes"]);

    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"hello");
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("ciphertext"), "{stderr}");
    assert!(stderr.contains("cannot be retried"), "{stderr}");
    assert_eq!(server.finish().len(), 2);
}

#[test]
fn wrong_encrypted_key_still_posts_once_then_fails_generically() {
    let server = TestServer::spawn(vec![
        burn_metadata(true),
        json(
            200,
            serde_json::json!({
                "slug": SLUG,
                "envelope": fixed_envelope(),
                "is_encrypted": true,
                "crypto_version": 1,
                "burn_after_read": true,
                "expires_at": "2026-07-29T12:00:00Z",
                "created_at": "2026-07-29T11:00:00Z"
            }),
        ),
    ]);
    let wrong_key = format!("{}A", &FIXED_KEY[..FIXED_KEY.len() - 1]);
    let target = format!("{}{SLUG}#{wrong_key}", server.origin);
    let output = run(&["consume", &target, "--yes"]);

    assert_eq!(output.status.code(), Some(7), "{output:?}");
    assert!(output.stdout.is_empty());
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .ends_with("Unable to decrypt this paste\n")
    );
    assert_eq!(server.finish().len(), 2);
}

#[test]
fn noninteractive_consumption_requires_yes_without_network_io() {
    let output = run(&["consume", SLUG]);

    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8(output.stderr).unwrap().contains("--yes"));
}

#[test]
fn normal_pastes_are_not_consumed() {
    let server = TestServer::spawn(vec![json(200, plaintext_paste("must not print"))]);
    let output = run(&["consume", SLUG, "--yes", "--server", &server.origin]);

    assert_eq!(output.status.code(), Some(3), "{output:?}");
    assert!(output.stdout.is_empty());
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("burn-after-read")
    );
    let requests = server.finish();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "GET");
}

#[test]
fn subsequent_not_found_after_preflight_is_generic() {
    let server = TestServer::spawn(vec![
        burn_metadata(false),
        json(
            404,
            serde_json::json!({
                "error": {"code": "not_found", "message": "Not found", "request_id": "request-404"}
            }),
        ),
    ]);
    let output = run(&["consume", SLUG, "--yes", "--server", &server.origin]);

    assert_eq!(output.status.code(), Some(4), "{output:?}");
    assert!(output.stdout.is_empty());
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        "faintly: this burn-after-read paste will be destroyed after reveal\nfaintly: paste not found\nfaintly: request ID: request-404\n"
    );
    assert_eq!(server.finish().len(), 2);
}

#[test]
fn parse_target_does_not_expose_keys_in_test_diagnostics() {
    let target = Target::parse(&format!("https://faintly.cv/{SLUG}#{FIXED_KEY}")).unwrap();
    assert!(!format!("{target:?}").contains(FIXED_KEY));
}
