# 0xbin CLI Repository Guidance

## Purpose

Build a fast, lightweight Rust command-line client for the existing 0xbin
service in the sibling `../0xbin` repository. The CLI is another frontend for
the same Go backend and SQLite database. It must not introduce a second
backend, persistence layer, account system, or incompatible protocol.

Before planning a behavioural change, read the applicable source-of-truth
documents:

1. `../0xbin/spec.md`
2. `../0xbin/docs/PRD.md`
3. `../0xbin/docs/TECHNICAL_DESIGN.md`
4. `../0xbin/docs/openapi.yaml`

If they conflict, `../0xbin/spec.md` wins. If CLI requirements would require a
server change, identify that dependency explicitly and change the server
contract first rather than hiding a forked behaviour in this repository.

## Product Boundary

The initial command surface is:

```text
0xbin put [FILE|-]
0xbin get <SLUG|URL>
0xbin consume <SLUG|URL>
```

Creation may accept title, language, `1h`/`24h`/`72h` expiry, burn-after-read,
client-side encryption, server override, and JSON output options. Retrieval
accepts a slug or complete sharing URL and may expose raw plaintext through a
flag. Consumption is always a separate deliberate action.

Do not add accounts, paste history, ordinary user deletion, custom slugs,
permanent pastes, file uploads, administration, interactive TUI screens,
clipboard dependencies, telemetry, or automatic language detection without an
explicit scope decision.

The hosted backend is `https://0xbin.app`. Use it by default. A command-line
server option and `OXBIN_URL` exist only for self-hosted instances and local
development; do not require configuration before the hosted service can be
used.

## Behavioral Guidelines

These guidelines bias toward caution over speed. Use judgment for trivial
tasks.

### Think Before Coding

- Do not assume or hide confusion. State assumptions explicitly.
- If multiple interpretations exist, present them rather than choosing
  silently.
- If a simpler approach exists, say so and push back when warranted.
- If material requirements are unclear, stop, name the ambiguity, and ask.

### Simplicity First

- Write the minimum code that solves the requested problem.
- Add no speculative features, abstractions, flexibility, or configuration.
- Do not handle scenarios that the system makes impossible.
- If an implementation is substantially longer than necessary, simplify it.
- Ask whether a senior engineer would consider the design overcomplicated.

### Surgical Changes

- Touch only what the task requires and clean up only consequences of the
  current change.
- Do not improve, refactor, reformat, or delete adjacent code without need.
- Match the repository's established style.
- Mention unrelated dead code rather than removing it.
- Every changed line must trace to the requested outcome.

### Goal-Driven Execution

- Translate requests into verifiable success criteria before implementation.
- For bugs and validation, reproduce the failure in a test before fixing it.
- For refactors, establish passing tests before and after the change.
- For multi-step work, state a brief plan in the form `step -> verification`.
- Continue until the defined checks pass; do not stop at an unverified
  implementation.

## Non-Negotiable Security Semantics

- Plaintext pastes are unlisted, not private.
- Sensitive content should use client-side encryption.
- Encryption is AES-256-GCM with a fresh random 32-byte key and 12-byte IV.
- Encode keys, IVs, and ciphertext as unpadded Base64url.
- Append the encryption key to the returned URL fragment locally. The server
  must never receive the fragment key.
- Strip and retain URL fragments before constructing any HTTP request.
- Never log or persist paste bodies, titles, language values, decrypted
  metadata, ciphertext keys, complete encrypted URLs, or raw API bodies.
- Zeroize key material where practical and keep it in memory only as long as
  required.
- Use one generic decryption failure for missing, malformed, wrong, or
  corrupted keys and ciphertext.
- A GET never consumes a burn-after-read paste. Only an explicit consume POST
  may reveal it.
- For encrypted burn pastes, warn that the server consumes ciphertext before
  the client can verify the key.
- Preserve the backend's generic not-found behaviour for missing, expired,
  deleted, and consumed pastes.
- Enforce the same UTF-8 byte limits as the backend before upload: content
  1 MiB, title 200 bytes, and language 64 bytes.

## Engineering Rules

- Use stable Rust and edition 2024.
- Keep the CLI synchronous; do not add Tokio or another async runtime.
- Prefer the standard library and small, focused dependencies.
- Keep reusable models, validation, URL parsing, cryptography, and API logic in
  the library. Keep argument parsing, terminal formatting, and exit handling in
  the binary.
- Send result data and paste content to stdout. Send diagnostics to stderr.
- Keep `--json` output versionable and stable for scripts and future agents.
- Use explicit HTTP connect/read/write timeouts and bounded response reads.
- Respect common proxy environment variables through the HTTP client.
- Do not follow redirects across origins when doing so could expose sensitive
  request data.
- Map validation, not-found, rate-limit, network, decryption, and internal
  failures to documented stable exit codes.
- Treat all server values and paste content as untrusted input.
- Add compatibility vectors shared with the browser Web Crypto implementation
  before declaring encryption complete.

## Expected Structure

```text
src/main.rs       argument parsing, output, and exit codes
src/lib.rs        reusable public surface
src/api.rs        synchronous HTTP client
src/crypto.rs     AES-GCM and fragment-key handling
src/model.rs      versioned API wire models and validation
src/target.rs     slug and sharing-URL parsing
tests/            CLI, HTTP, and browser-compatibility tests
```

The future 0xbin MCP may depend on this library. Do not add MCP runtime
dependencies to the CLI package; create a separate package when that work
begins.

## Skills and MCP

No custom skill or MCP server is required for ordinary implementation. The
behavioral guidance above is part of this tracked file, not a custom skill.
This file is the durable source for repository-specific behaviour.

- Use an available Rust security or release skill only when its documented
  workflow directly applies and read its `SKILL.md` before acting.
- Add a project-specific skill only after a multi-step workflow repeats and is
  stable enough to automate. Good later candidates are crypto compatibility
  verification and cross-platform release checks.
- GitHub integration is optional after a remote, issues, pull requests, and CI
  exist. It is not needed for local edits or Git commands.
- Browser automation is optional for generating or verifying Web Crypto
  compatibility fixtures against the sibling frontend.
- The planned 0xbin MCP is a separate product interface, not a development
  dependency and not part of the CLI MVP.
- Do not add filesystem, database, Redis, Kubernetes, or generic scraping MCP
  servers; they duplicate local capabilities or do not match 0xbin.

## Change Workflow

1. Identify the applicable phase in the local `implementation.md`.
2. Inspect the sibling API contract and current CLI code.
3. State assumptions when the contract leaves a choice open.
4. Make the smallest coherent change.
5. Add positive and negative tests.
6. Run the relevant verification commands.
7. Report changes, verification, and remaining risks.

Do not implement later phases opportunistically. Update the ignored local plan
when sequencing changes; put durable product or protocol decisions in tracked
documentation.

## Verification

Run the applicable subset, and run all of them before release:

```text
cargo fmt --check
cargo check
cargo clippy --all-targets --all-features -- -D warnings
cargo test
cargo build --release
```

Security-critical changes require negative tests for malformed targets,
oversized UTF-8 input, wrong keys, malformed envelopes, corrupt ciphertext,
redirects, fragment leakage, server errors, and burn confirmation.
