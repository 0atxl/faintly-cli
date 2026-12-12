use std::{
    ffi::{OsStr, OsString},
    fs::File,
    io::{self, IsTerminal, Read, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

use faintly_cli::{
    api::{ApiClient, ClientError, DEFAULT_SERVER_URL},
    crypto::{DecryptionError, decrypt_payload, encrypt_payload, with_key_fragment},
    model::{
        CreatePasteRequest, CreatePasteResponse, Expiry, GetPasteResponse, MAX_CONTENT_BYTES,
        PlaintextPayload,
    },
    target::{Target, TargetError},
};
use lexopt::prelude::*;
use serde::Serialize;
use url::Url;

const HELP: &str = "\
faintly — a lightweight command-line client for Faintly

Plaintext pastes are unlisted, not private. Use --encrypt for sensitive text.

Usage:
  faintly put [FILE|-] [OPTIONS]
  faintly get <SLUG|URL>
  faintly consume <SLUG|URL>
  faintly help

Put options:
  --title <TEXT>       Optional title
  --language <NAME>    Optional language name
  --expiry <DURATION>  Expire after 1h, 24h (default), or 72h
  --once               Burn after one deliberate read; unopened expiry is 72h
  --encrypt            Encrypt title, language, and content locally
  --server <URL>       Override FAINTLY_URL and https://faintly.cv
  --json               Emit stable versioned JSON

Get options:
  --raw                Use the plaintext raw endpoint
  --server <URL>       Override FAINTLY_URL and the sharing-URL origin
  --json               Emit stable versioned JSON
";

const PUT_HELP: &str = "\
Usage: faintly put [FILE|-] [OPTIONS]

Reads standard input when FILE is omitted or is `-`.

Options:
  --title <TEXT>       Optional title
  --language <NAME>    Optional language name
  --expiry <DURATION>  Expire after 1h, 24h (default), or 72h
  --once               Burn after one deliberate read; unopened expiry is 72h
  --encrypt            Encrypt title, language, and content locally
  --server <URL>       Override FAINTLY_URL and https://faintly.cv
  --json               Emit stable versioned JSON
  -h, --help           Show this help

Consume options:
  --yes                Confirm destruction without an interactive prompt
  --server <URL>       Override FAINTLY_URL and the sharing-URL origin
  --json               Emit stable versioned JSON
";

const GET_HELP: &str = "\
Usage: faintly get <SLUG|URL> [OPTIONS]

Writes paste content exactly to standard output. A normal get never consumes a
burn-after-read paste.

Options:
  --raw                Use the plaintext raw endpoint
  --server <URL>       Override FAINTLY_URL and the sharing-URL origin
  --json               Emit stable versioned JSON
  -h, --help           Show this help
";

const CONSUME_HELP: &str = "\
Usage: faintly consume <SLUG|URL> [OPTIONS]

Reveals and permanently destroys a burn-after-read paste. In an interactive
terminal, faintly asks for confirmation. Non-interactive use requires --yes.

For encrypted pastes, the server destroys the ciphertext before the key can be
verified. A wrong or missing key cannot be retried.

Options:
  --yes                Confirm destruction without an interactive prompt
  --server <URL>       Override FAINTLY_URL and the sharing-URL origin
  --json               Emit stable versioned JSON
  -h, --help           Show this help
";

fn main() -> ExitCode {
    let arguments = std::env::args_os().collect::<Vec<_>>();
    let json = arguments
        .iter()
        .skip(1)
        .any(|argument| argument == OsStr::new("--json"));
    match run(arguments) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            if json {
                print_error_json(&error);
            } else {
                eprintln!("faintly: {}", error.message);
                if let Some(request_id) = &error.request_id {
                    eprintln!("faintly: request ID: {request_id}");
                }
            }
            ExitCode::from(error.exit_code)
        }
    }
}

fn run(arguments: impl IntoIterator<Item = OsString>) -> Result<(), CliError> {
    let mut arguments = arguments.into_iter();
    let _program = arguments.next();
    let command = arguments.next();

    match command.as_deref() {
        None => {
            print!("{HELP}");
            Ok(())
        }
        Some(command) if matches!(command.to_str(), Some("help" | "--help" | "-h")) => {
            print!("{HELP}");
            Ok(())
        }
        Some(command) if matches!(command.to_str(), Some("version" | "--version" | "-V")) => {
            println!("faintly {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        Some(command) if command == "put" => put(arguments),
        Some(command) if command == "get" => get(arguments),
        Some(command) if command == "consume" => consume(arguments),
        Some(command) => Err(CliError::usage(format!(
            "unknown command `{}`",
            command.display()
        ))),
    }
}

fn put(arguments: impl IntoIterator<Item = OsString>) -> Result<(), CliError> {
    let options = parse_put(arguments)?;
    if options.help {
        print!("{PUT_HELP}");
        return Ok(());
    }

    let content = read_input(options.input.as_deref())?;
    let payload = PlaintextPayload::new(options.title, options.language, content);
    let encrypted = options
        .encrypt
        .then(|| encrypt_payload(&payload))
        .transpose()
        .map_err(|error| CliError::internal(error.to_string()))?;
    let request = match &encrypted {
        Some(encrypted) => {
            CreatePasteRequest::encrypted(encrypted.envelope.clone(), options.expiry, options.once)
        }
        None => CreatePasteRequest::plaintext(payload, options.expiry, options.once),
    };
    request
        .validate()
        .map_err(|error| CliError::validation(error.to_string()))?;

    let origin = Url::parse(&options.server).map_err(|_| CliError::usage("invalid server URL"))?;
    let client = ApiClient::new(origin).map_err(|error| CliError::usage(client_message(&error)))?;
    let created = client.create(&request).map_err(client_error)?;

    let url = match encrypted {
        Some(encrypted) => with_key_fragment(&created.url, encrypted.key())
            .map_err(|error| CliError::internal(error.to_string()))?,
        None => created.url.clone(),
    };
    print_created(&created, &url, options.json)
}

fn get(arguments: impl IntoIterator<Item = OsString>) -> Result<(), CliError> {
    let options = parse_get(arguments)?;
    if options.help {
        print!("{GET_HELP}");
        return Ok(());
    }

    let target = Target::parse(
        options
            .target
            .as_deref()
            .expect("parse_get requires a target unless help was requested"),
    )
    .map_err(|error| match error {
        TargetError::InvalidFragmentKey => CliError::decryption(DecryptionError.to_string()),
        TargetError::InvalidTarget => CliError::usage(error.to_string()),
    })?;
    let client = match resolve_server_override(options.server)? {
        Some(server) => {
            let origin = Url::parse(&server).map_err(|_| CliError::usage("invalid server URL"))?;
            ApiClient::new(origin).map_err(|error| CliError::usage(client_message(&error)))?
        }
        None => ApiClient::for_target(&target)
            .map_err(|error| CliError::usage(client_message(&error)))?,
    };

    if options.raw {
        let content = client.raw(target.slug()).map_err(client_error)?;
        return print_paste(
            &target,
            PlaintextPayload::new("", "", content),
            false,
            false,
            true,
            options.json,
        );
    }

    match client.retrieve(target.slug()).map_err(client_error)? {
        GetPasteResponse::Burn(_) => Err(CliError::validation(
            "this is a burn-after-read paste; use `faintly consume` to reveal it deliberately",
        )),
        GetPasteResponse::Paste(paste) if paste.is_encrypted => {
            let envelope = paste
                .envelope
                .expect("validated encrypted responses contain an envelope");
            let payload = decrypt_payload(&envelope, target.fragment_key().unwrap_or(""))
                .map_err(|error| CliError::decryption(error.to_string()))?;
            print_paste(&target, payload, true, false, false, options.json)
        }
        GetPasteResponse::Paste(paste) => {
            let payload = paste
                .payload
                .expect("validated plaintext responses contain a payload");
            print_paste(&target, payload, false, false, false, options.json)
        }
    }
}

fn consume(arguments: impl IntoIterator<Item = OsString>) -> Result<(), CliError> {
    let options = parse_consume(arguments)?;
    if options.help {
        print!("{CONSUME_HELP}");
        return Ok(());
    }

    if !options.yes && !io::stdin().is_terminal() {
        return Err(CliError::usage(
            "non-interactive consumption requires `--yes`",
        ));
    }

    let target = parse_target(options.target.as_deref().expect("target is required"))?;
    let client = client_for_target(&target, options.server)?;
    let confirmation = client.retrieve(target.slug()).map_err(client_error)?;
    let encrypted = match confirmation {
        GetPasteResponse::Burn(confirmation) => confirmation.is_encrypted,
        GetPasteResponse::Paste(_) => {
            return Err(CliError::validation(
                "this paste is not burn-after-read and cannot be consumed",
            ));
        }
    };

    if encrypted {
        eprintln!(
            "faintly: warning: this encrypted burn-after-read paste will destroy its ciphertext before the key can be verified; a wrong or missing key cannot be retried"
        );
    } else {
        eprintln!("faintly: this burn-after-read paste will be destroyed after reveal");
    }
    if !options.yes && !confirm_consume()? {
        eprintln!("consumption cancelled");
        return Ok(());
    }

    let paste = client.consume(target.slug()).map_err(client_error)?;
    if !paste.burn_after_read {
        return Err(CliError::service("invalid response from Faintly"));
    }
    if paste.is_encrypted {
        let envelope = paste
            .envelope
            .expect("validated encrypted responses contain an envelope");
        let payload = decrypt_payload(&envelope, target.fragment_key().unwrap_or(""))
            .map_err(|error| CliError::decryption(error.to_string()))?;
        print_paste(&target, payload, true, true, false, options.json)
    } else {
        let payload = paste
            .payload
            .expect("validated plaintext responses contain a payload");
        print_paste(&target, payload, false, true, false, options.json)
    }
}

fn confirm_consume() -> Result<bool, CliError> {
    eprint!("Reveal and destroy this paste? [y/N] ");
    io::stderr()
        .flush()
        .map_err(|error| CliError::runtime(format!("failed to write confirmation: {error}")))?;
    let mut answer = String::new();
    io::stdin()
        .read_line(&mut answer)
        .map_err(|error| CliError::runtime(format!("failed to read confirmation: {error}")))?;
    Ok(matches!(answer.trim(), "y" | "Y" | "yes" | "YES"))
}

struct PutOptions {
    input: Option<PathBuf>,
    title: String,
    language: String,
    expiry: Expiry,
    once: bool,
    encrypt: bool,
    server: String,
    json: bool,
    help: bool,
}

struct GetOptions {
    target: Option<String>,
    raw: bool,
    server: Option<String>,
    json: bool,
    help: bool,
}

struct ConsumeOptions {
    target: Option<String>,
    yes: bool,
    server: Option<String>,
    json: bool,
    help: bool,
}

fn parse_put(arguments: impl IntoIterator<Item = OsString>) -> Result<PutOptions, CliError> {
    let mut parser = lexopt::Parser::from_args(arguments);
    let mut input = None;
    let mut title = None;
    let mut language = None;
    let mut expiry = None;
    let mut once = false;
    let mut once_seen = false;
    let mut encrypt = false;
    let mut encrypt_seen = false;
    let mut server = None;
    let mut json = false;
    let mut json_seen = false;
    let mut help = false;

    while let Some(argument) = parser
        .next()
        .map_err(|error| CliError::usage(error.to_string()))?
    {
        match argument {
            Long("title") => {
                reject_duplicate(&title, "--title")?;
                title = Some(
                    parser
                        .value()
                        .map_err(|error| CliError::usage(error.to_string()))?
                        .string()
                        .map_err(|error| CliError::usage(error.to_string()))?,
                );
            }
            Long("language") => {
                reject_duplicate(&language, "--language")?;
                language = Some(
                    parser
                        .value()
                        .map_err(|error| CliError::usage(error.to_string()))?
                        .string()
                        .map_err(|error| CliError::usage(error.to_string()))?,
                );
            }
            Long("expiry") => {
                reject_duplicate(&expiry, "--expiry")?;
                let value = parser
                    .value()
                    .map_err(|error| CliError::usage(error.to_string()))?
                    .string()
                    .map_err(|error| CliError::usage(error.to_string()))?;
                expiry = Some(value.parse().map_err(
                    |error: faintly_cli::model::ValidationError| CliError::usage(error.to_string()),
                )?);
            }
            Long("once") => {
                if once_seen {
                    return Err(CliError::usage("duplicate option `--once`"));
                }
                once = true;
                once_seen = true;
            }
            Long("encrypt") => {
                if encrypt_seen {
                    return Err(CliError::usage("duplicate option `--encrypt`"));
                }
                encrypt = true;
                encrypt_seen = true;
            }
            Long("server") => {
                reject_duplicate(&server, "--server")?;
                server = Some(
                    parser
                        .value()
                        .map_err(|error| CliError::usage(error.to_string()))?
                        .string()
                        .map_err(|error| CliError::usage(error.to_string()))?,
                );
            }
            Long("json") => {
                if json_seen {
                    return Err(CliError::usage("duplicate option `--json`"));
                }
                json = true;
                json_seen = true;
            }
            Short('h') | Long("help") => help = true,
            Value(value) => {
                if input.is_some() {
                    return Err(CliError::usage("multiple input files"));
                }
                input = Some(PathBuf::from(value));
            }
            _ => return Err(CliError::usage(argument.unexpected().to_string())),
        }
    }

    if once && expiry.is_some() {
        return Err(CliError::usage(
            "`--once` and `--expiry` cannot be used together",
        ));
    }

    let server = resolve_server_override(server)?.unwrap_or_else(|| DEFAULT_SERVER_URL.to_owned());

    Ok(PutOptions {
        input,
        title: title.unwrap_or_default(),
        language: language.unwrap_or_default(),
        expiry: if once {
            Expiry::ThreeDays
        } else {
            expiry.unwrap_or(Expiry::OneDay)
        },
        once,
        encrypt,
        server,
        json,
        help,
    })
}

fn parse_get(arguments: impl IntoIterator<Item = OsString>) -> Result<GetOptions, CliError> {
    let mut parser = lexopt::Parser::from_args(arguments);
    let mut target = None;
    let mut raw = false;
    let mut raw_seen = false;
    let mut server = None;
    let mut json = false;
    let mut json_seen = false;
    let mut help = false;

    while let Some(argument) = parser
        .next()
        .map_err(|error| CliError::usage(error.to_string()))?
    {
        match argument {
            Long("raw") => {
                if raw_seen {
                    return Err(CliError::usage("duplicate option `--raw`"));
                }
                raw = true;
                raw_seen = true;
            }
            Long("server") => {
                reject_duplicate(&server, "--server")?;
                server = Some(
                    parser
                        .value()
                        .map_err(|error| CliError::usage(error.to_string()))?
                        .string()
                        .map_err(|error| CliError::usage(error.to_string()))?,
                );
            }
            Long("json") => {
                if json_seen {
                    return Err(CliError::usage("duplicate option `--json`"));
                }
                json = true;
                json_seen = true;
            }
            Short('h') | Long("help") => help = true,
            Value(value) => {
                if target.is_some() {
                    return Err(CliError::usage("multiple paste targets"));
                }
                target = Some(
                    value
                        .string()
                        .map_err(|error| CliError::usage(error.to_string()))?,
                );
            }
            _ => return Err(CliError::usage(argument.unexpected().to_string())),
        }
    }

    if target.is_none() && !help {
        return Err(CliError::usage("missing paste slug or URL"));
    }

    Ok(GetOptions {
        target,
        raw,
        server,
        json,
        help,
    })
}

fn parse_consume(
    arguments: impl IntoIterator<Item = OsString>,
) -> Result<ConsumeOptions, CliError> {
    let mut parser = lexopt::Parser::from_args(arguments);
    let mut target = None;
    let mut yes = false;
    let mut yes_seen = false;
    let mut server = None;
    let mut json = false;
    let mut json_seen = false;
    let mut help = false;

    while let Some(argument) = parser
        .next()
        .map_err(|error| CliError::usage(error.to_string()))?
    {
        match argument {
            Long("yes") => {
                if yes_seen {
                    return Err(CliError::usage("duplicate option `--yes`"));
                }
                yes = true;
                yes_seen = true;
            }
            Long("server") => {
                reject_duplicate(&server, "--server")?;
                server = Some(
                    parser
                        .value()
                        .map_err(|error| CliError::usage(error.to_string()))?
                        .string()
                        .map_err(|error| CliError::usage(error.to_string()))?,
                );
            }
            Long("json") => {
                if json_seen {
                    return Err(CliError::usage("duplicate option `--json`"));
                }
                json = true;
                json_seen = true;
            }
            Short('h') | Long("help") => help = true,
            Value(value) => {
                if target.is_some() {
                    return Err(CliError::usage("multiple paste targets"));
                }
                target = Some(
                    value
                        .string()
                        .map_err(|error| CliError::usage(error.to_string()))?,
                );
            }
            _ => return Err(CliError::usage(argument.unexpected().to_string())),
        }
    }

    if target.is_none() && !help {
        return Err(CliError::usage("missing paste slug or URL"));
    }

    Ok(ConsumeOptions {
        target,
        yes,
        server,
        json,
        help,
    })
}

fn parse_target(value: &str) -> Result<Target, CliError> {
    Target::parse(value).map_err(|error| match error {
        TargetError::InvalidFragmentKey => CliError::decryption(DecryptionError.to_string()),
        TargetError::InvalidTarget => CliError::usage(error.to_string()),
    })
}

fn client_for_target(target: &Target, server: Option<String>) -> Result<ApiClient, CliError> {
    match resolve_server_override(server)? {
        Some(server) => {
            let origin = Url::parse(&server).map_err(|_| CliError::usage("invalid server URL"))?;
            ApiClient::new(origin).map_err(|error| CliError::usage(client_message(&error)))
        }
        None => {
            ApiClient::for_target(target).map_err(|error| CliError::usage(client_message(&error)))
        }
    }
}

fn resolve_server_override(explicit: Option<String>) -> Result<Option<String>, CliError> {
    match explicit {
        Some(server) => Ok(Some(server)),
        None => std::env::var_os("FAINTLY_URL")
            .map(|server| {
                server
                    .into_string()
                    .map_err(|_| CliError::usage("FAINTLY_URL is not valid UTF-8"))
            })
            .transpose(),
    }
}

fn reject_duplicate<T>(value: &Option<T>, option: &str) -> Result<(), CliError> {
    if value.is_some() {
        return Err(CliError::usage(format!("duplicate option `{option}`")));
    }
    Ok(())
}

fn read_input(path: Option<&Path>) -> Result<String, CliError> {
    let bytes = match path {
        None => read_bounded(io::stdin().lock())?,
        Some(path) if path.as_os_str() == OsStr::new("-") => read_bounded(io::stdin().lock())?,
        Some(path) => {
            let file = File::open(path)
                .map_err(|error| CliError::runtime(format!("failed to open input: {error}")))?;
            read_bounded(file)?
        }
    };
    String::from_utf8(bytes).map_err(|_| CliError::validation("input is not valid UTF-8"))
}

fn read_bounded(reader: impl Read) -> Result<Vec<u8>, CliError> {
    let mut bytes = Vec::new();
    reader
        .take((MAX_CONTENT_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|error| CliError::internal(format!("failed to read input: {error}")))?;
    if bytes.len() > MAX_CONTENT_BYTES {
        return Err(CliError::validation(format!(
            "paste content is {} bytes; maximum is {MAX_CONTENT_BYTES}",
            bytes.len()
        )));
    }
    Ok(bytes)
}

fn write_content(content: &[u8]) -> Result<(), CliError> {
    io::stdout()
        .lock()
        .write_all(content)
        .map_err(|error| CliError::runtime(format!("failed to write output: {error}")))
}

#[derive(Serialize)]
struct PutJson<'a> {
    version: u8,
    slug: &'a str,
    url: &'a str,
    expires_at: &'a str,
}

fn print_created(created: &CreatePasteResponse, url: &str, json: bool) -> Result<(), CliError> {
    if json {
        let output = serde_json::to_string(&PutJson {
            version: 1,
            slug: &created.slug,
            url,
            expires_at: &created.expires_at,
        })
        .map_err(|_| CliError::internal("failed to encode JSON output"))?;
        println!("{output}");
    } else {
        println!("{url}");
    }
    Ok(())
}

#[derive(Serialize)]
struct PasteJson<'a> {
    version: u8,
    slug: &'a str,
    content: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    language: Option<&'a str>,
    encrypted: bool,
    consumed: bool,
    raw: bool,
}

fn print_paste(
    target: &Target,
    payload: PlaintextPayload,
    encrypted: bool,
    consumed: bool,
    raw: bool,
    json: bool,
) -> Result<(), CliError> {
    if json {
        let output = serde_json::to_string(&PasteJson {
            version: 1,
            slug: target.slug(),
            content: &payload.content,
            title: (!raw).then_some(payload.title.as_str()),
            language: (!raw).then_some(payload.language.as_str()),
            encrypted,
            consumed,
            raw,
        })
        .map_err(|_| CliError::internal("failed to encode JSON output"))?;
        println!("{output}");
        Ok(())
    } else {
        write_content(payload.content.as_bytes())
    }
}

#[derive(Serialize)]
struct ErrorJson<'a> {
    version: u8,
    error: ErrorBody<'a>,
}

#[derive(Serialize)]
struct ErrorBody<'a> {
    code: ErrorKind,
    message: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    request_id: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    retry_after_seconds: Option<u64>,
}

fn print_error_json(error: &CliError) {
    let output = serde_json::to_string(&ErrorJson {
        version: 1,
        error: ErrorBody {
            code: error.kind,
            message: &error.message,
            request_id: error.request_id.as_deref(),
            retry_after_seconds: error.retry_after_seconds,
        },
    })
    .expect("the CLI error JSON schema is serializable");
    println!("{output}");
}

fn client_error(error: ClientError) -> CliError {
    match error {
        ClientError::Validation(error) => CliError::validation(error.to_string()),
        ClientError::Timeout | ClientError::Transport => CliError::network(error.to_string()),
        ClientError::Api(failure) => {
            let mut cli_error = match failure.status {
                400 | 413 => CliError::validation("Faintly rejected the request"),
                404 => CliError::not_found("paste not found"),
                429 => CliError::rate_limited("Faintly rate limit exceeded"),
                500..=599 => CliError::service("Faintly service is unavailable"),
                _ => CliError::service("Faintly API request failed"),
            };
            cli_error.request_id = Some(failure.request_id);
            cli_error.retry_after_seconds = failure.retry_after_seconds;
            cli_error
        }
        ClientError::InvalidServer | ClientError::InvalidSlug => CliError::usage(error.to_string()),
        ClientError::Redirect(_)
        | ClientError::UnexpectedStatus(_)
        | ClientError::UnexpectedContentType { .. }
        | ClientError::ResponseTooLarge { .. }
        | ClientError::InvalidResponse => CliError::service(error.to_string()),
    }
}

fn client_message(error: &ClientError) -> String {
    error.to_string()
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
enum ErrorKind {
    Usage,
    Validation,
    NotFound,
    RateLimited,
    Network,
    Decryption,
    Service,
    Internal,
}

struct CliError {
    message: String,
    exit_code: u8,
    kind: ErrorKind,
    request_id: Option<String>,
    retry_after_seconds: Option<u64>,
}

impl CliError {
    fn usage(message: impl Into<String>) -> Self {
        Self::new(message, ErrorKind::Usage, 2)
    }

    fn validation(message: impl Into<String>) -> Self {
        Self::new(message, ErrorKind::Validation, 3)
    }

    fn not_found(message: impl Into<String>) -> Self {
        Self::new(message, ErrorKind::NotFound, 4)
    }

    fn rate_limited(message: impl Into<String>) -> Self {
        Self::new(message, ErrorKind::RateLimited, 5)
    }

    fn network(message: impl Into<String>) -> Self {
        Self::new(message, ErrorKind::Network, 6)
    }

    fn decryption(message: impl Into<String>) -> Self {
        Self::new(message, ErrorKind::Decryption, 7)
    }

    fn service(message: impl Into<String>) -> Self {
        Self::new(message, ErrorKind::Service, 8)
    }

    fn internal(message: impl Into<String>) -> Self {
        Self::new(message, ErrorKind::Internal, 1)
    }

    fn runtime(message: impl Into<String>) -> Self {
        Self::internal(message)
    }

    fn new(message: impl Into<String>, kind: ErrorKind, exit_code: u8) -> Self {
        Self {
            message: message.into(),
            exit_code,
            kind,
            request_id: None,
            retry_after_seconds: None,
        }
    }
}
