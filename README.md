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

## Development

The project uses stable Rust with the 2024 edition.

```text
cargo fmt --check
cargo check
cargo clippy --all-targets --all-features -- -D warnings
cargo test
cargo build --release
```

The server contract and security semantics live in the sibling `0xbin`
repository. See `AGENTS.md` before changing behaviour.
