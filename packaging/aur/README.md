# AUR packaging for frm

`PKGBUILD` builds `frm-rs` from the `v$pkgver` git tag.

## Publishing a new version

1. Update `pkgver` in `PKGBUILD`.
2. Make sure the matching `v$pkgver` tag exists and the release workflow has
   attached the tarballs.
3. Regenerate `.SRCINFO`:

   ```bash
   cd packaging/aur
   makepkg --printsrcinfo > .SRCINFO
   ```

4. Push to the AUR:

   ```bash
   git clone ssh://aur@aur.archlinux.org/frm-rs.git /tmp/frm-rs-aur
   cp PKGBUILD .SRCINFO /tmp/frm-rs-aur/
   cd /tmp/frm-rs-aur
   git add PKGBUILD .SRCINFO
   git commit -m "upgpkg: frm-rs $pkgver-1"
   git push
   ```
