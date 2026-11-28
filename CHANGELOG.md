# Changelog

## 0.1.0

### Added

- **sando and sdo, first stage.** `Sando.toml` is found by walking up, read strictly and resolved once for both `sdo` and an app's build script: locales checked against their catalogues, names and direction derived from CLDR with overrides for what it lacks, and entries expanded per locale. `sando::build::configure()` writes the result as constants for `sando::include_config!()`, `sando::listener()` binds where `sdo` says, `sdo check` shows what a configuration resolves to, and `sdo serve` builds the assets and the app in release mode and runs it.
- **`sdo build`, hashed assets and `sando::Assets`.** Assets are published under content-hashed names with the references between them rewritten, the app finds them through `sando::Assets`, and `sdo build` crawls the running app into `dist/`.

### Changed

- **A release needs only `RELEASE_TOKEN`.** Without the Apple signing secrets the macOS `sdo` is published unsigned with a warning; installs through mise, cargo-binstall or curl are unaffected, and a browser download needs `xattr -d com.apple.quarantine sdo`. Without `CARGO_REGISTRY_TOKEN` crates.io is skipped with a warning and the GitHub release carries the binaries alone. Adding either secret turns its step on with no other change.

### Fixed

- **Review fixes for sdo serve and Sando.toml.** `sdo serve` refuses an address already in use, gives the app `/dev/null` as stdin, probes loopback for an unspecified address, forwards SIGHUP and SIGQUIT, and stops the whole process group on exit or readiness failure; `{assets}` is shell-quoted and steps get `SANDO_ASSETS`; braces after `$` and unknown names are no longer placeholders; files beside the catalogues are not mistaken for locales; a symlinked `Sando.toml` is found; `site.origin` must be a bare origin; and a version releases only with its changelog section.
