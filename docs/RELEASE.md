# Release checks

Test against the reviewed Faintly service revision
[`94c18f0`](https://github.com/0atxl/faintly/commit/94c18f0a66c551f8e5f8126cec5e08b0319b6471).
Use synthetic data for plaintext, encrypted and one-time paste checks.
Keep content, keys and full sharing URLs out of logs.

Run the README development checks, `cargo audit` and `cargo publish --dry-run --locked`.
Verify the hosted HTTPS endpoint and the self-hosted override before publishing.
The release tag must match the manifest version. Check all platform archives
and their SHA-256 sums. Publish the `faintly` crate before `faintly-mcp` and
use the [Arch packaging guide](../packaging/aur/README.md) for the AUR.
