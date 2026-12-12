# AUR packaging

`PKGBUILD` and `.SRCINFO` still target the published v0.1.2 archive. Keep
its package name, binary name and checksum together until a Faintly release
is published.

For the first Faintly release, start with `PKGBUILD.template`. Use an
available AUR package name and the exact version and SHA-256 from the signed-off
release artifacts. Verify with `makepkg --verifysource`, build with
`makepkg -f`, test the package and regenerate `.SRCINFO` with
`makepkg --printsrcinfo > .SRCINFO`. Publishing to the AUR is a separate step.
