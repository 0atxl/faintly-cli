use std::{
    fs,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    path::PathBuf,
    process::{Command, Output, Stdio},
    sync::atomic::{AtomicU64, Ordering},
    thread::{self, JoinHandle},
};

use faintly_cli::model::MAX_CONTENT_BYTES;
use serde_json::Value;

const SLUG: &str = "radiantcolorfulpomeranian";
const URL: &str = "https://faintly.cv/radiantcolorfulpomeranian";
const EXPIRES_AT: &str = "2026-07-29T12:00:00Z";

#[derive(Debug)]
struct CapturedRequest {
    method: String,
    path: String,
    body: Vec<u8>,
}

struct TestServer {
    origin: String,
    handle: JoinHandle<CapturedRequest>,
}

impl TestServer {
    fn spawn() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let origin = format!("http://{}/", listener.local_addr().unwrap());
        let handle = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let request = read_request(&mut stream);
            let body = serde_json::to_vec(&serde_json::json!({
                "slug": SLUG,
                "url": URL,
                "expires_at": EXPIRES_AT
            }))
            .unwrap();
            write!(
                stream,
                "HTTP/1.1 201 Created\r\n\
                 Content-Type: application/json\r\n\
                 Content-Length: {}\r\n\
                 Connection: close\r\n\r\n",
                body.len()
            )
            .unwrap();
            stream.write_all(&body).unwrap();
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
    let mut lines = headers.split("\r\n");
    let mut request_line = lines.next().unwrap().split_whitespace();
    let method = request_line.next().unwrap().to_owned();
    let path = request_line.next().unwrap().to_owned();
    let content_length = lines
        .filter_map(|line| line.split_once(':'))
        .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, value)| value.trim().parse::<usize>().ok())
        .unwrap_or(0);
    while bytes.len() < header_end + content_length {
        let mut chunk = [0_u8; 4096];
        let count = stream.read(&mut chunk).unwrap();
        assert!(count > 0);
        bytes.extend_from_slice(&chunk[..count]);
    }
    CapturedRequest {
        method,
        path,
        body: bytes[header_end..header_end + content_length].to_vec(),
    }
}

fn run(args: &[&str], stdin: &[u8]) -> Output {
    run_with_faintly_url(args, stdin, None)
}

fn run_with_faintly_url(args: &[&str], stdin: &[u8], faintly_url: Option<&str>) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_faintly"));
    command.args(args);
    match faintly_url {
        Some(value) => {
            command.env("FAINTLY_URL", value);
        }
        None => {
            command.env_remove("FAINTLY_URL");
        }
    }
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(stdin).unwrap();
    child.wait_with_output().unwrap()
}

fn temporary_file(contents: &[u8]) -> PathBuf {
    static NEXT_FILE: AtomicU64 = AtomicU64::new(0);
    let path = std::env::temp_dir().join(format!(
        "faintly-cli-put-{}-{}",
        std::process::id(),
        NEXT_FILE.fetch_add(1, Ordering::Relaxed)
    ));
    fs::write(&path, contents).unwrap();
    path
}

#[test]
fn puts_stdin_and_prints_only_the_canonical_url() {
    let server = TestServer::spawn();
    let output = run_with_faintly_url(
        &[
            "put",
            "--title",
            "Example",
            "--language",
            "rust",
            "--expiry",
            "1h",
        ],
        b"fn main() {}\n",
        Some(&server.origin),
    );

    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, format!("{URL}\n").as_bytes());
    assert!(output.stderr.is_empty());

    let captured = server.finish();
    assert_eq!(captured.method, "POST");
    assert_eq!(captured.path, "/api/v1/pastes");
    let body: Value = serde_json::from_slice(&captured.body).unwrap();
    assert_eq!(body["mode"], "plaintext");
    assert_eq!(body["payload"]["version"], 1);
    assert_eq!(body["payload"]["title"], "Example");
    assert_eq!(body["payload"]["language"], "rust");
    assert_eq!(body["payload"]["content"], "fn main() {}\n");
    assert_eq!(body["expiry"], "1h");
    assert_eq!(body["burn_after_read"], false);
}

#[test]
fn once_reads_a_file_and_emits_versioned_content_free_json() {
    let server = TestServer::spawn();
    let path = temporary_file(b"secret text");
    let output = run_with_faintly_url(
        &[
            "put",
            "--once",
            "--json",
            "--server",
            &server.origin,
            path.to_str().unwrap(),
        ],
        b"",
        Some("not a valid URL"),
    );
    fs::remove_file(path).unwrap();

    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty());
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        result,
        serde_json::json!({
            "version": 1,
            "slug": SLUG,
            "url": URL,
            "expires_at": EXPIRES_AT
        })
    );
    assert!(!String::from_utf8_lossy(&output.stdout).contains("secret text"));

    let captured = server.finish();
    let body: Value = serde_json::from_slice(&captured.body).unwrap();
    assert_eq!(body["expiry"], "72h");
    assert_eq!(body["burn_after_read"], true);
}

#[test]
fn defaults_to_one_day_without_burn_after_read() {
    let server = TestServer::spawn();
    let output = run(
        &["put", "--server", &server.origin],
        b"default expiry paste",
    );

    assert!(output.status.success(), "{output:?}");
    let captured = server.finish();
    let body: Value = serde_json::from_slice(&captured.body).unwrap();
    assert_eq!(body["expiry"], "24h");
    assert_eq!(body["burn_after_read"], false);
}

#[test]
fn rejects_oversized_input_before_upload() {
    let output = run(&["put"], &vec![b'x'; MAX_CONTENT_BYTES + 1]);

    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("1048577 bytes"), "{stderr}");
    assert!(!stderr.contains(&"x".repeat(64)), "{stderr}");
}

#[test]
fn rejects_invalid_content_and_metadata_before_upload() {
    let oversized_title = "x".repeat(201);
    let oversized_language = "é".repeat(33);
    for (args, stdin, expected) in [
        (vec!["put"], b"".as_slice(), "paste content is required"),
        (
            vec!["put", "--title", &oversized_title],
            b"x".as_slice(),
            "title is 201 bytes",
        ),
        (
            vec!["put", "--language", &oversized_language],
            b"x".as_slice(),
            "language is 66 bytes",
        ),
    ] {
        let output = run(&args, stdin);
        assert_eq!(output.status.code(), Some(3), "{output:?}");
        assert!(output.stdout.is_empty());
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(stderr.contains(expected), "{stderr}");
    }
}

#[cfg(unix)]
#[test]
fn rejects_non_utf8_content_before_upload() {
    let output = run(&["put"], &[0xff]);

    assert_eq!(output.status.code(), Some(3), "{output:?}");
    assert!(output.stdout.is_empty());
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        "faintly: input is not valid UTF-8\n"
    );
}

#[test]
fn rejects_duplicate_and_conflicting_options() {
    for (args, expected) in [
        (&["put", "--json", "--json"][..], "duplicate option"),
        (
            &["put", "--once", "--expiry", "72h"][..],
            "cannot be used together",
        ),
        (&["put", "first", "second"][..], "multiple input files"),
    ] {
        let output = run(args, b"");
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        if args.contains(&"--json") {
            assert!(output.stderr.is_empty());
            let error: Value = serde_json::from_slice(&output.stdout).unwrap();
            assert_eq!(error["version"], 1);
            assert_eq!(error["error"]["code"], "usage");
            assert!(
                error["error"]["message"]
                    .as_str()
                    .unwrap()
                    .contains(expected)
            );
        } else {
            assert!(output.stdout.is_empty());
            let stderr = String::from_utf8(output.stderr).unwrap();
            assert!(stderr.contains(expected), "{stderr}");
        }
    }
}
