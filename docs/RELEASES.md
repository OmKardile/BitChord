# Release process

Every release is a git tag; the CI-less flow is one script:

```bash
scripts/release.sh v1.10.1-build.1
```

It does, in order:

1. `./gradlew assembleProdRelease` (via `scripts/build-apk.sh`, which
   bootstraps `.tools/` if missing).
2. `apksigner verify` on the output — prints the signer cert; the
   script fails if verification fails.
3. Copies the APK to `dist/BitChord-<tag>.apk` (gitignored).
4. Creates the GitHub Release from that tag (needs `GITHUB_TOKEN` with
   `repo` scope) and uploads the APK.

### Version numbering

The app's own version comes from the root build script
(`versionCode` 43, `versionName` "1.10.1" at the time of forking). This
fork adds a `-build.N` suffix in tags/Releases only — the APK's
`versionName` stays upstream's, because the in-app updater parses it.

### Checklist before cutting one

- [ ] `git status` clean on `main`
- [ ] upstream merged (see docs/FORK-NOTES.md for the sync procedure)
- [ ] `keystore.properties` present (else the release ships unsigned —
      say so in the notes)
- [ ] tag created with `git tag -a vX… -m "…"` and pushed
