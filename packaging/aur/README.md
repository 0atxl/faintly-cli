# AUR package preparation

This directory intentionally holds a template rather than a publishable AUR
package. A stable AUR package must verify the exact GitHub release archive.

After the `v0.1.2` release succeeds:

1. Download `0xbin-v0.1.2-x86_64-unknown-linux-gnu.tar.gz` and read its
   SHA-256 value from `SHA256SUMS`.
2. Copy `PKGBUILD.template` to `PKGBUILD` and replace
   `REPLACE_WITH_SHA256SUM` with that value.
3. Run `makepkg --verifysource`, then `makepkg -f` and test the resulting
   package locally.
4. Generate `.SRCINFO` with `makepkg --printsrcinfo > .SRCINFO`.
5. Commit only `PKGBUILD` and `.SRCINFO` to the `0xbin-cli` AUR package
   repository and push with the AUR SSH remote.

Users will then be able to install the package through an AUR helper such as
`yay -S 0xbin-cli`. It is not an official Arch repository package, so it is
not directly available through `pacman -S`.
