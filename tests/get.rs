use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    process::{Command, Output, Stdio},
    thread::{self, JoinHandle},
};

const SLUG: &str = "radiantcolorfulpomeranian";

#[derive(Debug)]
struct CapturedRequest {
    method: String,
    path: String,
}

struct ResponseSpec {
    status: u16,
    content_type: &'static str,
    body: Vec<u8>,
}

struct TestServer {
    origin: String,
    handle: JoinHandle<CapturedRequest>,
}

impl TestServer {
    fn spawn(response: ResponseSpec) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let origin = format!("http://{}/", listener.local_addr().unwrap());
        let handle = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let request = read_request(&mut stream);
            let reason = match response.status {
                200 => "OK",
                404 => "Not Found",
                _ => "Response",
            };
            write!(
                stream,
                "HTTP/1.1 {} {reason}\r\n\
                 Content-Type: {}\r\n\
                 Content-Length: {}\r\n\
                 Connection: close\r\n\r\n",
                response.status,
                response.content_type,
                response.body.len()
            )
            .unwrap();
            stream.write_all(&response.body).unwrap();
            request
        });
        Self { origin, handle }
    }

    fn finish(self) -> CapturedRequest {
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

fn run(args: &[&str], faintly_url: Option<&str>) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_faintly"));
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    match faintly_url {
        Some(value) => {
            command.env("FAINTLY_URL", value);
        }
        None => {
            command.env_remove("FAINTLY_URL");
        }
    }
    command.output().unwrap()
}

fn json_response(body: serde_json::Value) -> ResponseSpec {
    ResponseSpec {
        status: 200,
        content_type: "application/json",
        body: serde_json::to_vec(&body).unwrap(),
    }
}

fn paste_response(content: &str) -> ResponseSpec {
    json_response(serde_json::json!({
        "slug": SLUG,
        "payload": {
            "version": 1,
            "title": "",
            "language": "text",
            "content": content
        },
        "is_encrypted": false,
        "burn_after_read": false,
        "expires_at": "2026-07-29T12:00:00Z",
        "created_at": "2026-07-29T11:00:00Z"
    }))
}

#[test]
fn gets_a_complete_url_and_preserves_content_exactly() {
    let server = TestServer::spawn(paste_response("first line\nsecond line"));
    let target = format!("{}{SLUG}", server.origin);
    let output = run(&["get", &target], None);

    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"first line\nsecond line");
    assert!(output.stderr.is_empty());

    let captured = server.finish();
    assert_eq!(captured.method, "GET");
    assert_eq!(captured.path, format!("/api/v1/pastes/{SLUG}"));
}

#[test]
fn get_json_is_versioned_and_contains_paste_data() {
    let server = TestServer::spawn(paste_response("structured content"));
    let output = run(&["get", SLUG, "--json", "--server", &server.origin], None);

    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty());
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap(),
        serde_json::json!({
            "version": 1,
            "slug": SLUG,
            "content": "structured content",
            "title": "",
            "language": "text",
            "encrypted": false,
            "consumed": false,
            "raw": false
        })
    );
    assert_eq!(server.finish().method, "GET");
}

#[test]
fn raw_uses_the_raw_endpoint_and_faintly_url_for_a_bare_slug() {
    let server = TestServer::spawn(ResponseSpec {
        status: 200,
        content_type: "text/plain; charset=utf-8",
        body: b"raw content without newline".to_vec(),
    });
    let output = run(&["get", SLUG, "--raw"], Some(&server.origin));

    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"raw content without newline");
    assert!(output.stderr.is_empty());

    let captured = server.finish();
    assert_eq!(captured.method, "GET");
    assert_eq!(captured.path, format!("/api/v1/pastes/{SLUG}/raw"));
}

#[test]
fn get_refuses_burn_pastes_without_consuming() {
    let server = TestServer::spawn(json_response(serde_json::json!({
        "burn_after_read": true,
        "is_encrypted": false
    })));
    let output = run(
        &["get", SLUG, "--server", &server.origin],
        Some("not a valid URL"),
    );

    assert_eq!(output.status.code(), Some(3), "{output:?}");
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("burn-after-read"), "{stderr}");
    assert!(stderr.contains("consume"), "{stderr}");

    let captured = server.finish();
    assert_eq!(captured.method, "GET");
    assert_eq!(captured.path, format!("/api/v1/pastes/{SLUG}"));
}

#[test]
fn preserves_generic_not_found_failures() {
    let server = TestServer::spawn(ResponseSpec {
        status: 404,
        content_type: "application/json",
        body: serde_json::to_vec(&serde_json::json!({
            "error": {
                "code": "not_found",
                "message": "Not found",
                "request_id": "request-404"
            }
        }))
        .unwrap(),
    });
    let output = run(&["get", SLUG, "--server", &server.origin], None);

    assert_eq!(output.status.code(), Some(4), "{output:?}");
    assert!(output.stdout.is_empty());
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        "faintly: paste not found\nfaintly: request ID: request-404\n"
    );
    assert_eq!(server.finish().method, "GET");
}

#[test]
fn json_errors_are_versioned_and_include_the_safe_request_id() {
    let server = TestServer::spawn(ResponseSpec {
        status: 404,
        content_type: "application/json",
        body: serde_json::to_vec(&serde_json::json!({
            "error": {
                "code": "not_found",
                "message": "Not found",
                "request_id": "request-json-404"
            }
        }))
        .unwrap(),
    });
    let output = run(&["get", SLUG, "--json", "--server", &server.origin], None);

    assert_eq!(output.status.code(), Some(4), "{output:?}");
    assert!(output.stderr.is_empty());
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap(),
        serde_json::json!({
            "version": 1,
            "error": {
                "code": "not_found",
                "message": "paste not found",
                "request_id": "request-json-404"
            }
        })
    );
    assert_eq!(server.finish().method, "GET");
}

#[test]
fn requires_one_target_and_rejects_duplicate_options() {
    for (args, expected) in [
        (&["get"][..], "missing paste slug or URL"),
        (&["get", SLUG, "anotherpaste"][..], "multiple paste targets"),
        (
            &["get", SLUG, "--raw", "--raw"][..],
            "duplicate option `--raw`",
        ),
        (
            &[
                "get",
                SLUG,
                "--server",
                "https://one.example",
                "--server",
                "https://two.example",
            ][..],
            "duplicate option `--server`",
        ),
    ] {
        let output = run(args, None);
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        assert!(output.stdout.is_empty());
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(stderr.contains(expected), "{stderr}");
    }
}
