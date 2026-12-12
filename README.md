# Faintly CLI

`faintly` is a fast, lightweight command-line client for the existing
[Faintly](https://github.com/0atxl/faintly) service. It uses the same HTTP API and backend as the web
client; it does not run another server or database.

The CLI provides three commands.

```text
faintly put [FILE|-]
faintly get <SLUG|URL>
faintly consume <SLUG|URL>
```

The CLI supports plaintext and client-side encrypted pastes, timed expiry,
and deliberate burn-after-read consumption. Accounts, paste listings, ordinary
user deletion, file uploads, and administration are outside its scope.

## Install

Install [faintly from crates.io](https://crates.io/crates/faintly) with Cargo
or use the [Arch Linux package](https://aur.archlinux.org/packages/faintly) with an AUR helper.

```sh
cargo install faintly --locked
# Alternatively, on Arch Linux
yay -S faintly
```

Prebuilt binaries for Linux, macOS and Windows are available on
[GitHub Releases](https://github.com/0atxl/faintly-cli/releases/latest).

### Migrating from 0xbin

Install `faintly` and update scripts to call it instead of `0xbin`. The old
Cargo package `zeroxbin-cli` and AUR package `0xbin-cli` do not automatically
switch commands. For self-hosted instances, transfer your `OXBIN_URL` value
to `FAINTLY_URL` before using the new command. Without an override,
uploads go to the public service at `https://faintly.cv`.

## Plaintext creation

Create a paste from standard input or one local text file:

```text
printf 'hello\n' | faintly put
faintly put example.txt --title Example --language rust --expiry 1h
faintly put example.txt --once
```

Creation uses `https://faintly.cv` by default. `--server <URL>` overrides
`FAINTLY_URL` for self-hosted instances and local development.

Human-readable output is only the canonical sharing URL. `--json` emits one
line with a stable, content-free result shape:

```json
{"version":1,"slug":"radiantcolorfulpomeranian","url":"https://faintly.cv/radiantcolorfulpomeranian","expires_at":"2026-07-29T12:00:00Z"}
```

## Plaintext retrieval

Retrieve using either a slug or a complete sharing URL:

```text
faintly get radiantcolorfulpomeranian
faintly get https://faintly.cv/radiantcolorfulpomeranian
faintly get radiantcolorfulpomeranian --raw
```

Both normal and raw retrieval write the paste content exactly to standard
output without adding a newline. `--raw` uses the backend plaintext endpoint.
A normal `get` never consumes a burn-after-read paste; use the separate
`consume` command to reveal one deliberately.

## Burn-after-read consumption

```text
faintly consume <SLUG|URL>
```

The command fetches only burn metadata, warns that the paste will be destroyed,
then asks for confirmation in an interactive terminal. Scripts must pass
`--yes`. For encrypted burn pastes, the server destroys the ciphertext before
the CLI can verify the fragment key, so a wrong or missing key cannot be
retried.

## Client-side encryption

Add `--encrypt` when creating sensitive text:

```text
printf 'sensitive text\n' | faintly put --encrypt
```

The CLI encrypts the title, language, and content locally with AES-256-GCM.
The server receives only a ciphertext envelope; the generated key is appended
to the returned sharing URL after `#`. Keep that complete URL secret. Retrieve
an encrypted paste with its complete URL so the CLI can decrypt it locally.
Missing, malformed, wrong, or corrupted keys and ciphertext all report the
same generic decryption failure.

## Script contract

Pass `--json` to `put`, `get`, or `consume` for one versioned JSON object on
standard output. Successful `get` and `consume` objects contain `version`,
`slug`, `content`, `encrypted`, `consumed`, and `raw`; non-raw results also
contain `title` and `language`. `put` continues to return its versioned
content-free creation result. JSON errors have the shape
`{"version":1,"error":{"code":"…","message":"…"}}` and include a
server `request_id` or `retry_after_seconds` only when safely available.

Without `--json`, paste content and successful command results go to standard
output and diagnostics go to standard error. Server request IDs are included
in human-readable diagnostics when available.

| Exit code | Meaning |
| --- | --- |
| 0 | Success |
| 1 | Internal CLI failure |
| 2 | Usage error |
| 3 | Validation failure |
| 4 | Generic not found |
| 5 | Rate limited |
| 6 | Network or timeout failure |
| 7 | Decryption failure |
| 8 | Service or protocol failure |

## Development

To install from this checkout, run `cargo install --path . --locked`.

Release checks and the Faintly server contract revision are listed
in [docs/RELEASE.md](docs/RELEASE.md).

```text
cargo fmt --check
cargo check
cargo clippy --all-targets --all-features -- -D warnings
cargo test
cargo build --release
```

The server contract and security semantics live in the sibling `faintly`
repository. See `AGENTS.md` before changing behaviour.
