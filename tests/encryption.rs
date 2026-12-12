use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    process::{Command, Output, Stdio},
    thread::{self, JoinHandle},
};

use faintly_cli::{
    crypto::decrypt_payload,
    model::{Algorithm, CRYPTO_VERSION, CiphertextEnvelope, PlaintextPayload},
    target::Target,
};
use serde_json::Value;

const SLUG: &str = "radiantcolorfulpomeranian";
const FIXED_KEY: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8";

struct CapturedRequest {
    method: String,
    path: String,
    body: Vec<u8>,
}

struct ResponseSpec {
    status: u16,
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
            let reason = if response.status == 201 {
                "Created"
            } else {
                "OK"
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
    let method = request_line.next().unwrap().to_owned();
    let path = request_line.next().unwrap().to_owned();
    let content_length = headers
        .lines()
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
    let mut child = Command::new(env!("CARGO_BIN_EXE_faintly"))
        .args(args)
        .env_remove("FAINTLY_URL")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(stdin).unwrap();
    child.wait_with_output().unwrap()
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
fn encrypted_put_keeps_plaintext_and_key_out_of_the_request() {
    let server = TestServer::spawn(ResponseSpec {
        status: 201,
        body: serde_json::to_vec(&serde_json::json!({
            "slug": SLUG,
            "url": format!("https://faintly.cv/{SLUG}"),
            "expires_at": "2026-07-29T12:00:00Z"
        }))
        .unwrap(),
    });
    let content = "sensitive CLI content";
    let output = run(
        &[
            "put",
            "--encrypt",
            "--title",
            "Private title",
            "--language",
            "text",
            "--server",
            &server.origin,
        ],
        content.as_bytes(),
    );

    assert!(output.status.success(), "{output:?}");
    let share_url = String::from_utf8(output.stdout).unwrap();
    let target = Target::parse(share_url.trim()).unwrap();
    let key = target.fragment_key().unwrap();
    let captured = server.finish();
    assert_eq!(captured.method, "POST");
    assert_eq!(captured.path, "/api/v1/pastes");
    assert!(!captured.path.contains(key));
    let request_text = String::from_utf8_lossy(&captured.body);
    assert!(!request_text.contains(content));
    assert!(!request_text.contains("Private title"));
    assert!(!request_text.contains(key));

    let body: Value = serde_json::from_slice(&captured.body).unwrap();
    assert_eq!(body["mode"], "encrypted");
    let envelope: CiphertextEnvelope = serde_json::from_value(body["payload"].clone()).unwrap();
    assert_eq!(
        decrypt_payload(&envelope, key),
        Ok(PlaintextPayload::new("Private title", "text", content))
    );
    assert_web_crypto_decrypts(&envelope, key, content);
}

#[test]
fn encrypted_get_decrypts_the_browser_web_crypto_vector() {
    let server = TestServer::spawn(ResponseSpec {
        status: 200,
        body: serde_json::to_vec(&serde_json::json!({
            "slug": SLUG,
            "envelope": fixed_envelope(),
            "is_encrypted": true,
            "crypto_version": 1,
            "burn_after_read": false,
            "expires_at": "2026-07-29T12:00:00Z",
            "created_at": "2026-07-29T11:00:00Z"
        }))
        .unwrap(),
    });
    let target = format!("{}{SLUG}#{FIXED_KEY}", server.origin);
    let output = run(&["get", &target], b"");

    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, "hello".as_bytes());
    assert!(output.stderr.is_empty());
    let captured = server.finish();
    assert_eq!(captured.method, "GET");
    assert_eq!(captured.path, format!("/api/v1/pastes/{SLUG}"));
    assert!(!captured.path.contains(FIXED_KEY));
}

#[test]
fn encrypted_get_reports_all_key_failures_generically() {
    let server = TestServer::spawn(ResponseSpec {
        status: 200,
        body: serde_json::to_vec(&serde_json::json!({
            "slug": SLUG,
            "envelope": fixed_envelope(),
            "is_encrypted": true,
            "crypto_version": 1,
            "burn_after_read": false,
            "expires_at": "2026-07-29T12:00:00Z",
            "created_at": "2026-07-29T11:00:00Z"
        }))
        .unwrap(),
    });
    let wrong_key = format!("{}A", &FIXED_KEY[..FIXED_KEY.len() - 1]);
    let target = format!("{}{SLUG}#{wrong_key}", server.origin);
    let output = run(&["get", &target], b"");

    assert_eq!(output.status.code(), Some(7), "{output:?}");
    assert!(output.stdout.is_empty());
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        "faintly: Unable to decrypt this paste\n"
    );
    assert_eq!(server.finish().method, "GET");
}

#[test]
fn malformed_fragment_keys_report_the_same_generic_decryption_failure() {
    let output = run(
        &[
            "get",
            "https://faintly.cv/radiantcolorfulpomeranian#not+base64",
        ],
        b"",
    );

    assert_eq!(output.status.code(), Some(7), "{output:?}");
    assert!(output.stdout.is_empty());
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        "faintly: Unable to decrypt this paste\n"
    );
}

fn assert_web_crypto_decrypts(envelope: &CiphertextEnvelope, key: &str, content: &str) {
    let script = r#"
const { webcrypto } = require('node:crypto');
const decode = (value) => Buffer.from(value.replace(/-/g, '+').replace(/_/g, '/'), 'base64');
(async () => {
  const [key, iv, ciphertext, content] = process.argv.slice(1);
  const cryptoKey = await webcrypto.subtle.importKey('raw', decode(key), { name: 'AES-GCM' }, false, ['decrypt']);
  const plaintext = await webcrypto.subtle.decrypt({ name: 'AES-GCM', iv: decode(iv) }, cryptoKey, decode(ciphertext));
  const payload = JSON.parse(new TextDecoder().decode(plaintext));
  if (payload.title !== 'Private title' || payload.language !== 'text' || payload.content !== content || payload.version !== 1) process.exit(1);
})().catch(() => process.exit(1));
"#;
    let output = Command::new("node")
        .args([
            "-e",
            script,
            key,
            &envelope.iv,
            &envelope.ciphertext,
            content,
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
}
