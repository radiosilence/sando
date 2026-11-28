# sando: a toolchain for server-rendered askama sites

_default:
    @just --list

# Everything CI checks short of the audit and the release builds: formatting,
# clippy with warnings as errors, the tests (which build and serve the
# example), the changelog, the versions and the workflows.
check:
    cargo fmt --all -- --check
    cargo clippy --workspace --all-targets --locked -- -D warnings
    cargo test --workspace --locked
    python3 -m unittest scripts/test_changelog.py
    python3 scripts/changelog.py --lint
    python3 scripts/versions.py
    actionlint

# The checks that take seconds: the lockfile matches the manifests, and formatting.
fast:
    cargo metadata --locked --format-version 1 > /dev/null
    cargo fmt --all -- --check

# Format the Rust code.
fmt:
    cargo fmt --all

# Check Cargo.lock against the RustSec advisory database; ignores live in .cargo/audit.toml.
audit:
    cargo audit

# Run the example site with sdo, as a site using sando would.
dev:
    cd examples/minimal && cargo run -q -p sando-cli -- serve

# Fail unless every version states the one version the repository ships at.
versions:
    python3 scripts/versions.py

# Open the release PR: `just release patch|minor|major`, or an exact version.
# Merging it publishes the crates and the GitHub release; tags are never pushed by hand.
release version *args:
    scripts/release.sh {{version}} {{args}}

# Install the git hooks.
hooks:
    lefthook install

# Write CHANGELOG.md from the fragments in changelog.d/. `--stdout` prints it instead.
changelog *args:
    python3 scripts/changelog.py {{args}}
