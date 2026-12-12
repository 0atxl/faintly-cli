# Arch packaging

After publishing the `faintly` crate, copy `PKGBUILD.template` to `PKGBUILD`
in the new AUR checkout. Set the released version and use the SHA-256 from
the corresponding crates.io index entry. Never reuse an earlier binary archive
checksum. Run `makepkg --verifysource`, `makepkg --cleanbuild` and
`makepkg --printsrcinfo > .SRCINFO`. Check the installed command before
publishing. Request a merge of the previous listing only after the new one works.
