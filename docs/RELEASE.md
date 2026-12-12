# Release checklist

The CLI contract is verified against the Faintly server contract at commit
`61fc947` (`spec.md` and `docs/openapi.yaml`). Before a release, obtain a clean
checkout of that exact revision; do not use an unrelated dirty sibling tree as
release evidence.

Run the complete local gate:

```text
cargo fmt --check
cargo check
cargo clippy --all-targets --all-features -- -D warnings
cargo test
cargo build --release
cargo audit
```

Run the plaintext and encrypted create/get/consume flows against the pinned
server before publishing. Keep test content and sharing URLs synthetic: test
logs must not contain real paste content, keys, or encrypted sharing URLs.

The CI workflow verifies Linux x86_64, Linux aarch64, macOS, and Windows release
builds. A tagged release must publish archives with SHA-256 checksums before it
is announced.

## Local evidence — 2026-07-29

- RustSec scanned 1,172 advisories against `Cargo.lock` with no findings.
- Every locked dependency reported an SPDX license expression; none reported
  `NOASSERTION`.
- The complete Rust gate passed (format, check, Clippy, 53 tests, and release
  build).
- A clean temporary backend worktree at `61fc947` passed CLI plaintext,
  burn-after-read, and encrypted create/retrieve smoke flows.
