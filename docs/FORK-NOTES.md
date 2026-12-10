# Fork notes

One rule for this fork: **upstream's app code is upstream's.** Everything
under `app/`, `shared/`, `sharedUi/`, `wearos/`, `tv/`, `native/`,
`backend/` is vendored verbatim from
[kushagrasinghx/BitChord](https://github.com/kushagrasinghx/BitChord) at
the version recorded below. Bugs in it are fixed upstream, then pulled.

What this fork owns: build tooling, release automation, packaging,
signing, and the docs that describe them. That split is deliberate — a
fork that patches app code drifts; a fork that only builds never does.

## What we vendor, at what version

| Path | Upstream commit | Notes |
|---|---|---|
| `app/`, `shared/`, `sharedUi/`, `wearos/`, `tv/`, `native/`, `backend/`, `gradle/`, root scripts | 1.10.1 (versionCode 43) | verbatim; `web/` not vendored (not needed for the APK) |

## What we add (outside the vendored tree)

- `scripts/build-apk.sh` — headless toolchain bootstrap + one command
  that produces the signed APK.
- `scripts/release.sh` — build → `apksigner` verify → tag → GitHub
  Release with the APK attached.
- `docs/BUILDING.md`, `docs/RELEASES.md`, this file.
- `.gitignore` additions: `.tools/`, `dist/`.

## Sync procedure (pulling upstream)

1. `git remote add upstream https://github.com/kushagrasinghx/BitChord`
2. `git fetch upstream && git merge upstream/main` — conflicts are
   expected **only** under `README.md`, `CHANGELOG.md`, `docs/`,
   `scripts/`; never under the vendored tree (if one appears there, a
   local edit leaked — investigate before resolving).
3. Rebuild + `apksigner verify`. If upstream bumped `versionCode`, our
   next tag suffix becomes `-build.N+1`.
4. Update the table above with the new upstream commit.

## What we deliberately do not do

- Redesign, reskin, or "improve" the UI — it is upstream's, and users
  coming from upstream expect it byte-for-byte.
- Patch the Go backend — it is a deployment artifact, referenced
  verbatim.
- Enable the desktop or web targets — out of scope for an APK fork;
  they remain in upstream for those who want them.
