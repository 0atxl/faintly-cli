# 0xbin CLI

`0xbin` is a fast, lightweight command-line client for the existing
[0xbin](../0xbin) service. It uses the same HTTP API and backend as the web
client; it does not run another server or database.

The planned command surface is intentionally small:

```text
0xbin put [FILE|-]
0xbin get <SLUG|URL>
0xbin consume <SLUG|URL>
```

The CLI will support plaintext and client-side encrypted pastes, timed expiry,
and deliberate burn-after-read consumption. Accounts, paste listings, ordinary
user deletion, file uploads, and administration are outside its scope.

## Plaintext creation

Create a paste from standard input or one local text file:

```text
printf 'hello\n' | 0xbin put
0xbin put example.txt --title Example --language rust --expiry 1h
0xbin put example.txt --once
```

Creation uses `https://0xbin.app` by default. `--server <URL>` overrides
`OXBIN_URL` for self-hosted instances and local development.

Human-readable output is only the canonical sharing URL. `--json` emits one
line with a stable, content-free result shape:

```json
{"version":1,"slug":"radiantcolorfulpomeranian","url":"https://0xbin.app/radiantcolorfulpomeranian","expires_at":"2026-07-29T12:00:00Z"}
```

## Plaintext retrieval

Retrieve using either a slug or a complete sharing URL:

```text
0xbin get radiantcolorfulpomeranian
0xbin get https://0xbin.app/radiantcolorfulpomeranian
0xbin get radiantcolorfulpomeranian --raw
```

Both normal and raw retrieval write the paste content exactly to standard
output without adding a newline. `--raw` uses the backend plaintext endpoint.
A normal `get` never consumes a burn-after-read paste; use the separate
`consume` command to reveal one deliberately.

## Burn-after-read consumption

```text
0xbin consume <SLUG|URL>
```

The command fetches only burn metadata, warns that the paste will be destroyed,
then asks for confirmation in an interactive terminal. Scripts must pass
`--yes`. For encrypted burn pastes, the server destroys the ciphertext before
the CLI can verify the fragment key, so a wrong or missing key cannot be
retried.

## Client-side encryption

Add `--encrypt` when creating sensitive text:

```text
printf 'sensitive text\n' | 0xbin put --encrypt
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

The project uses stable Rust with the 2024 edition.

## Install

Use a release archive for your platform and verify its published SHA-256
checksum before placing `0xbin` on your `PATH`. Developers can build from a
clean checkout with `cargo build --release`; the binary is
`target/release/0xbin` (`0xbin.exe` on Windows).

Rust users can install the published crate with:

```text
cargo install zeroxbin-cli
```

Arch Linux users can install the published AUR package with an AUR helper:

```text
yay -S 0xbin-cli
# or: paru -S 0xbin-cli
```

`pacman -S 0xbin-cli` is unavailable unless the package is accepted into an
official Arch repository. The AUR metadata is maintained in
[`packaging/aur`](packaging/aur) and installs the verified Linux x86_64 GitHub
release archive.

Release validation and the pinned 0xbin server contract revision are recorded
in [docs/RELEASE.md](docs/RELEASE.md).

```text
cargo fmt --check
cargo check
cargo clippy --all-targets --all-features -- -D warnings
cargo test
cargo build --release
```

The server contract and security semantics live in the sibling `0xbin`
repository. See `AGENTS.md` before changing behaviour.
