# Release process

1. Update the version in `[workspace.package]` and the **CHANGELOG** entry.
2. `cargo test --workspace` — all green, no exceptions.
3. Tag and push:

   ```bash
   git tag -a vX.Y.Z -m "see CHANGELOG"
   git push origin vX.Y.Z
   ```

4. CI builds the tag and attaches artifacts. Manual local artifacts:

   ```bash
   cargo build --release
   tar czf bitchord-vX.Y.Z-x86_64-linux.tar.gz        -C target/release bitchord bitchord-backend bitchord-web        bitchord-tv bitchord-wear bitchord-tools
   ```

5. Draft the GitHub Release from the tag; upload the tarball and the
   `docs/screenshots/` set; paste the CHANGELOG section for the version.

SemVer: breaking wire/behaviour changes bump MAJOR; new features MINOR;
fixes PATCH.
