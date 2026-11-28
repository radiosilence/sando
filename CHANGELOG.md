# Changelog

## Unreleased

### Added

- **sando and sdo, first stage.** `Sando.toml` is found by walking up, read strictly and resolved once for both `sdo` and an app's build script: locales checked against their catalogues, names and direction derived from CLDR with overrides for what it lacks, and entries expanded per locale. `sando::build::configure()` writes the result as constants for `sando::include_config!()`, `sando::listener()` binds where `sdo` says, `sdo check` shows what a configuration resolves to, and `sdo serve` builds the assets and the app in release mode and runs it.

### Changed

- **The macOS `sdo` ships unsigned until the signing secrets are set.** A release no longer fails for want of the Apple signing secrets: the macOS build is signed and notarised when they are present, and published unsigned with a warning otherwise. Installs through mise, cargo-binstall or curl are unaffected; a browser download needs `xattr -d com.apple.quarantine sdo`.
