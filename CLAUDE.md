# sando

A toolchain for server-rendered Rust sites built with askama. It ships two crates at one version: `sando`, an optional library (typed configuration from `Sando.toml` through a build script, and `listener()`), and `sando-cli`, the `sdo` binary that validates the configuration, publishes the assets, builds the app, runs it, crawls it into `dist/` and (later) reloads it. The first consumer is radiosilence/blit. The design and the staged plan are issue #1; read it before changing the contract or the configuration.

The project follows the kōan standard (radiosilence/koan, `STANDARD.md`).

## The contract

The app is any HTTP server. `sdo` sets `SANDO_ADDR` (or passes `LISTEN_FDS`) and `SANDO_ASSETS`, waits for `[app].ready` to answer 200, and passes SIGINT, SIGTERM, SIGHUP and SIGQUIT on. Nothing else is asked of the app, so nothing in `sdo` may assume the app is Rust.

## Git

Work in pull requests, squash-merged. Commits are signed. Merge `main` into a branch rather than rebasing a pushed one.

## Changelog

Every PR but Dependabot's adds one fragment, `changelog.d/unreleased/<section>/<pr>-<slug>.md`, one line: `- **Lead.** Detail.` `CHANGELOG.md` is written only by the release (`scripts/release.sh` runs `changelog.py --release`): a pull request adds its fragment and leaves `CHANGELOG.md` alone, so two open PRs never conflict over it. `just changelog --stdout` previews it. `scripts/changelog.py` and `scripts/test_changelog.py` are koan's, byte for byte.

## Releasing

`just release patch|minor|major` opens the release PR; merging it publishes `sando`, then `sando-cli`, to crates.io, then the GitHub release with `sdo-<target>.tar.gz` for `x86_64-unknown-linux-musl`, `aarch64-unknown-linux-musl` and `aarch64-apple-darwin`. Those asset names are a contract with mise's `github:` backend and cargo-binstall. Tags are never pushed by hand. The release needs `RELEASE_TOKEN`. Without `CARGO_REGISTRY_TOKEN` it skips crates.io with a warning, and the crates go out with the next version released after the token is set. The macOS binary is signed and notarised only when the Apple signing secrets are set, and ships unsigned with a warning otherwise.

## CI/CD

One workflow, `.github/workflows/ci-cd.yml`, ending in `Checks`, the only required status. `changes` decides the domains (`rust`, `changelog`, `workflows`, `deps`); a new top-level source directory must be added to its `rust` allowlist.

## Check

`just check` runs what CI runs short of the audit and release builds. `just fast` is the pre-push check.

## Invariants

- **`Sando.toml` is read strictly.** Every table is `deny_unknown_fields`; an error names the key's path and line. `[ext.*]` is passed through unread, and the app reads its own table with `Project::ext`.
- **One parser for `sdo` and the build script** (`sando::config`), so the toolchain and the app cannot disagree about a site. `sdo check` resolves exactly what `configure()` does, CLDR names included.
- **Locale codes are canonical BCP 47,** since each is a URL segment and a catalogue path.
- **Catalogues match the locale list in both directions.**
- **A generated constant exists only when its key is set,** so code that needs it fails to compile without it.
- **ICU4X is pinned exactly** (`icu_locale = "=2.4.0"`): its display names are unstable API, and it runs only in build scripts and `sdo`.
- **The app runs in its own process group under `sdo`,** so a terminal's Ctrl-C reaches `sdo` alone and the app receives each signal once.
- **A SIGKILLed `sdo` leaves the app running.** Ending the app with its parent needs `PR_SET_PDEATHSIG` from an unsafe `pre_exec`, which the workspace's `unsafe_code = "forbid"` rules out, and exists only on Linux.
- **A version releases only with its `CHANGELOG.md` section**, so `0.0.0` never does.
- **An asset's published name is blit's scheme**: `name.<first 4 bytes of SHA-256, hex>.ext`, taken after its own references are rewritten. blit's `dist/` stays byte-identical across its switch to sando because of it.
- **Steps write to the staging directory, the app reads the published one**, so a step run again never sees published files.
- **The crawl writes only what answered 200**, follows no redirect, and clears `dist/` first.
- **`sdo build` stops the app with SIGINT**, then SIGTERM, then SIGKILL, ten seconds apart: SIGTERM is a request to drain, which the standard answers by serving on for an ingress, and a finished crawl needs none of that.
- **`sdo` is Unix-only**, for its signal handling; no Windows build is released.

## Where things live

- `crates/sando/src/config/`: discovery, the schema, validation (`mod.rs`), placeholders and entries (`pattern.rs`), locales, catalogues and CLDR names (`i18n.rs`), tests (`tests.rs`).
- `crates/sando/src/build.rs`: `configure()` and the generated source.
- `crates/sando/src/listener.rs`: `listener()`.
- `crates/sando/src/assets.rs`: `Assets` and its service; `manifest.rs`: the manifest's name and shape.
- `crates/sando/src/pipeline/`: hashing and publishing (`mod.rs`), finding references in CSS and JSON (`rewrite.rs`), tests (`tests.rs`).
- `crates/sando-cli/src/`: `main.rs` (commands), `assets.rs` (staging, steps, publishing), `app.rs` (cargo build, launch, readiness, signals), `crawl.rs` (`sdo build`'s crawl).
- `crates/sando-cli/tests/serve.rs` and `build.rs`: `sdo serve` and `sdo build`, end to end; `build.rs` also crawls sites served by Python's static file server. The standard puts end-to-end tests in a root `tests/`; a virtual workspace has no root package to hold them, so they sit with the binary they drive. The example builds into `target/e2e`, since the test's own cargo holds the workspace's target directory.
- `examples/minimal/`: the example site.
