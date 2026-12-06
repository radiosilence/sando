#!/usr/bin/env bash
# Builds each example but minimal, which the end-to-end tests build, with this
# checkout's sdo, and checks what the crawl wrote into its dist/: the page,
# linking the stylesheet by its hashed name; the stylesheet, naming the image
# by its hashed name; robots.txt under its own name; and nothing of sdo dev's
# client.
#
# Each example's tools come from its own mise.toml, which mise installs first.
# The repository's mise.toml is not read, so nothing else is installed; the
# Rust example has none, and builds with the cargo on PATH.
#
#   scripts/examples.sh            every example
#   scripts/examples.sh go hono    those named
set -euo pipefail

cd "$(dirname "$0")/.."
[ $# -gt 0 ] || set -- datastar go flask hono
cargo build --quiet --locked -p sando-cli
sdo=$PWD/target/debug/sdo
export MISE_CEILING_PATHS=$PWD/examples

# What the crawl should have written into the dist/ named.
check() {
  local dist=$1 css mark
  css=$(grep -o '/style\.[0-9a-f]\{8\}\.css' "$dist/index.html" | head -1) || {
    echo "index.html links no hashed stylesheet"
    return 1
  }
  [ -f "$dist$css" ] || { echo "$css was not written" && return 1; }
  mark=$(grep -o '/mark\.[0-9a-f]\{8\}\.svg' "$dist$css" | head -1) || {
    echo "$css names no hashed mark.svg"
    return 1
  }
  [ -f "$dist$mark" ] || { echo "$mark was not written" && return 1; }
  [ -f "$dist/robots.txt" ] || { echo "robots.txt was not written" && return 1; }
  if grep -q /_sando/ "$dist/index.html"; then
    echo "index.html carries sdo dev's client"
    return 1
  fi
}

failed=
for example in "$@"; do
  echo "== $example" >&2
  dir=examples/$example
  if ! (cd "$dir" && mise install --quiet && mise exec -- "$sdo" build); then
    failed="$failed $example"
  elif ! problem=$(check "$dir/dist"); then
    echo "$example: $problem" >&2
    failed="$failed $example"
  fi
done
if [ -n "$failed" ]; then
  echo "failed:$failed" >&2
  exit 1
fi
