use std::{
    ffi::{OsStr, OsString},
    fs::File,
    io::{self, Read},
    path::{Path, PathBuf},
    process::ExitCode,
};

use lexopt::prelude::*;
use serde::Serialize;
use url::Url;
use zeroxbin_cli::{
    api::{ApiClient, ClientError, DEFAULT_SERVER_URL},
    model::{CreatePasteRequest, CreatePasteResponse, Expiry, MAX_CONTENT_BYTES, PlaintextPayload},
};

const HELP: &str = "\
0xbin — a lightweight command-line client for 0xbin

Usage:
  0xbin put [FILE|-] [OPTIONS]
  0xbin get <SLUG|URL>
  0xbin consume <SLUG|URL>
  0xbin help

Put options:
  --title <TEXT>       Optional title
  --language <NAME>    Optional language name
  --expiry <DURATION>  Expire after 1h, 24h (default), or 72h
  --once               Burn after one deliberate read; unopened expiry is 72h
  --server <URL>       Override OXBIN_URL and https://0xbin.app
  --json               Emit stable versioned JSON
";

const PUT_HELP: &str = "\
Usage: 0xbin put [FILE|-] [OPTIONS]

Reads standard input when FILE is omitted or is `-`.

Options:
  --title <TEXT>       Optional title
  --language <NAME>    Optional language name
  --expiry <DURATION>  Expire after 1h, 24h (default), or 72h
  --once               Burn after one deliberate read; unopened expiry is 72h
  --server <URL>       Override OXBIN_URL and https://0xbin.app
  --json               Emit stable versioned JSON
  -h, --help           Show this help
";

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("0xbin: {}", error.message);
            ExitCode::from(error.exit_code)
        }
    }
}

fn run() -> Result<(), CliError> {
    let mut arguments = std::env::args_os();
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
            println!("0xbin {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        Some(command) if command == "put" => put(arguments),
        Some(command) if matches!(command.to_str(), Some("get" | "consume")) => {
            Err(CliError::usage(format!(
                "command `{}` is not implemented yet",
                command.display()
            )))
        }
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
    let request = CreatePasteRequest::plaintext(payload, options.expiry, options.once);
    request
        .validate()
        .map_err(|error| CliError::runtime(error.to_string()))?;

    let origin = Url::parse(&options.server).map_err(|_| CliError::usage("invalid server URL"))?;
    let client = ApiClient::new(origin).map_err(|error| CliError::usage(client_message(&error)))?;
    let created = client
        .create(&request)
        .map_err(|error| CliError::runtime(client_message(&error)))?;

    print_created(&created, options.json)
}

struct PutOptions {
    input: Option<PathBuf>,
    title: String,
    language: String,
    expiry: Expiry,
    once: bool,
    server: String,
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
                    |error: zeroxbin_cli::model::ValidationError| {
                        CliError::usage(error.to_string())
                    },
                )?);
            }
            Long("once") => {
                if once_seen {
                    return Err(CliError::usage("duplicate option `--once`"));
                }
                once = true;
                once_seen = true;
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

    let server = match server {
        Some(server) => server,
        None => match std::env::var_os("OXBIN_URL") {
            Some(server) => server
                .into_string()
                .map_err(|_| CliError::usage("OXBIN_URL is not valid UTF-8"))?,
            None => DEFAULT_SERVER_URL.to_owned(),
        },
    };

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
        server,
        json,
        help,
    })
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
    String::from_utf8(bytes).map_err(|_| CliError::runtime("input is not valid UTF-8"))
}

fn read_bounded(reader: impl Read) -> Result<Vec<u8>, CliError> {
    let mut bytes = Vec::new();
    reader
        .take((MAX_CONTENT_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|error| CliError::runtime(format!("failed to read input: {error}")))?;
    if bytes.len() > MAX_CONTENT_BYTES {
        return Err(CliError::runtime(format!(
            "paste content is {} bytes; maximum is {MAX_CONTENT_BYTES}",
            bytes.len()
        )));
    }
    Ok(bytes)
}

#[derive(Serialize)]
struct PutJson<'a> {
    version: u8,
    slug: &'a str,
    url: &'a str,
    expires_at: &'a str,
}

fn print_created(created: &CreatePasteResponse, json: bool) -> Result<(), CliError> {
    if json {
        let output = serde_json::to_string(&PutJson {
            version: 1,
            slug: &created.slug,
            url: &created.url,
            expires_at: &created.expires_at,
        })
        .map_err(|_| CliError::runtime("failed to encode JSON output"))?;
        println!("{output}");
    } else {
        println!("{}", created.url);
    }
    Ok(())
}

fn client_message(error: &ClientError) -> String {
    error.to_string()
}

struct CliError {
    message: String,
    exit_code: u8,
}

impl CliError {
    fn usage(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            exit_code: 2,
        }
    }

    fn runtime(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            exit_code: 1,
        }
    }
}
