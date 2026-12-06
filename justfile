# sandō: a toolchain for server-rendered askama sites

_default:
    @just --list

# Everything CI checks short of the audit and the release builds: formatting,
# clippy with warnings as errors, the tests (which build and serve the
# example), the examples in other languages, the changelog, the versions and
# the workflows.
check:
    cargo fmt --all -- --check
    cargo clippy --workspace --all-targets --locked -- -D warnings
    cargo test --workspace --locked
    scripts/examples.sh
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

# Run an example under sdo dev, as a site using sandō would: the Rust one, or
# `just dev datastar|go|flask|hono`. mise installs the example's tools from its own
# mise.toml, without the repository's.
dev example="minimal":
    cargo build -q --locked -p sando-cli
    cd examples/{{example}} && export MISE_CEILING_PATHS="$PWD/.." && mise install --quiet && mise exec -- ../../target/debug/sdo dev

# Build the examples but minimal with sdo build and check what the
# crawl wrote, as CI does: all of them, or those named.
examples *names:
    scripts/examples.sh {{names}}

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
