# sandō

A toolchain for server-rendered Rust sites built with askama. It ships two crates at one version: `sando`, an optional library (typed configuration from `Sando.toml` through a build script, and `listener()`), and `sando-cli`, the `sdo` binary that validates the configuration, publishes the assets, builds the app, runs it, makes what is deployed (pages, one binary or a Cloudflare Worker), and during development (`sdo dev`, issue #12) brings each change into the open pages in place. `sdo new` writes a site to start from. The first consumer is radiosilence/blit. The design and the staged plan are issue #1; read it before changing the contract or the configuration.

The project follows the kōan standard (radiosilence/koan, `STANDARD.md`).

## The contract

The app is any HTTP server. `sdo` sets `SANDO_ADDR` (or passes `LISTEN_FDS`) and `SANDO_ASSETS`, waits for `[app].ready` to answer 200, and passes SIGINT, SIGTERM, SIGHUP and SIGQUIT on. Under `sdo dev` the signal that ends the session is the first the running instance gets; an instance replaced by a swap gets SIGINT. Nothing else is asked of the app, so nothing in `sdo` may assume the app is Rust, but for `sdo new` and what a site asks for with `[routes]`.

## Git

Work in pull requests, squash-merged. Commits are signed. Merge `main` into a branch rather than rebasing a pushed one.

## Changelog

Every PR but Dependabot's adds one fragment, `changelog.d/unreleased/<section>/<pr>-<slug>.md`, one line: `- **Lead.** Detail.` `CHANGELOG.md` is written only by the release (`mise run release` runs `changelog.py --release`): a pull request adds its fragment and leaves `CHANGELOG.md` alone, so two open PRs never conflict over it. `mise run changelog --stdout` previews it. `mise run changelog` and `mise run changelog:test` are kōan's, byte for byte.

## Releasing

`mise run release patch|minor|major` opens the release PR; merging it publishes `sando`, then `sando-cli`, to crates.io, then the GitHub release with `sdo-<target>.tar.gz` for `x86_64-unknown-linux-musl`, `aarch64-unknown-linux-musl` and `aarch64-apple-darwin`. Those asset names are a contract with mise's `github:` backend and cargo-binstall. Tags are never pushed by hand. The release needs `RELEASE_TOKEN` and the Apple signing secrets, and fails without them. crates.io is reached by trusted publishing (both crates trust `ci-cd.yml` in this repository), so no registry token is stored. The crate job runs in the `crates-io` environment, which only `main` may use and which crates.io requires, so no other branch can publish.

## CI/CD

One workflow, `.github/workflows/ci-cd.yml`, ending in `Checks`, the only required status. `changes` decides the domains (`rust`, `changelog`, `workflows`, `deps`); a new top-level source directory must be added to its `rust` allowlist. A pull request, a release's included, runs the checks on Linux and builds nothing; the crates are packaged and `sdo` is built for every platform on main.

## Check

`mise run check` runs what CI runs short of the audit and release builds. `mise run browser`, part of it, needs Chrome and Node 22: a change to `dev/client.js` that it would not notice breaking adds to it. `mise run fast` is the pre-push check.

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
- **An asset's published name is blit's scheme**: `name.<first 4 bytes of SHA-256, hex>.ext`, taken after its own references are rewritten. blit's `dist/` stays byte-identical across its switch to sandō because of it.
- **Steps write to the staging directory, the app reads the published one**, so a step run again never sees published files.
- **A page is drawn ahead only if nothing says that it is somebody's**: the app said `true`, answered 200, set no cookie, and its `cache-control` and `vary` allow it. What is wrong there is served to everyone until the next build.
- **The crawl writes only what answered 200**, and the page for what is not there, which answered 404. It follows no redirect. `sdo build` clears `dist/` first.
- **A program carries its assets only when `sdo build` compiles it to be deployed**, by `SANDO_EMBED`, a variable between `sdo` and `sando::build` alone. In any other build `EMBEDDED` is `None` and the app reads `SANDO_ASSETS`, so `sdo dev` republishes an asset without compiling anything.
- **`_headers` gives no path a header it did not answer with, nor one twice.** Cloudflare joins what two rules set, so a rule for a directory is written only where every path in it has the same value.
- **`sando` compiles for `wasm32-unknown-unknown`** with every feature an app uses as it runs. What needs a socket or a file system is absent there.
- **`sdo build` stops the app with SIGINT**, then SIGTERM, then SIGKILL, ten seconds apart: SIGTERM is a request to drain, which the standard answers by serving on for an ingress, and a finished crawl needs none of that.
- **`sdo` is Unix-only**, for its signal handling; no Windows build is released.
- **`sdo dev` swaps instances blue/green.** A new instance starts on a fresh port beside the running one, and the proxy switches only once it is ready; a failed build or start leaves the old one serving. `[dev].overlap = false` is for an app that cannot run beside itself: the old one stops first, down to the last process of its group, since any of them may hold the port. The proxy closes its event streams and WebSockets, which a graceful shutdown would wait for, and holds requests until the new one is ready or has failed.
- **Whether to rebuild or restart is cargo's answer.** Every change beside `Sando.toml`, in the app's package or in a package it depends on by path (watched wherever it is), goes to `cargo build`; when it compiled nothing, the app is restarted from the same binary, so `sdo dev` needs no list of the files an app reads beside its own; `[dev].watch` names only what it reads from outside the site. A file a step names in `on` is the step's: when cargo compiles nothing for it, the app is left running.
- **A literal template patch is only a preview.** It is applied to documents the running app renders and replaced by the rebuilt app's own render. A tag change, a short literal that repeats, or a custom askama syntax waits for the rebuild instead.
- **`/_sando/` is the proxy's.** The client, its event stream and the frame for non-HTML documents live there, never in the app, so they survive restarts and `sdo build`, which crawls the app directly, never sees them.
- **The proxy injects only into whole documents**, never into a response to a Datastar request or a fragment, and passes event streams and upgraded connections through unbuffered.
- **The client shares the page with askamastar.** Datastar's patch of a whole page removes what the proxy injected, so the client keeps its state in memory and puts its overlay back, and it leaves alone what `askamastar::keep` marks (`data-keep`).
- **A page's morph keeps only what a person changed.** Fields typed into, ticked or chosen, details opened, dialogs and values Datastar binds are kept; everything else, hidden fields above all, takes the fresh render.

- **A template of `sdo new` is an example in this repository,** linked into `crates/sando-cli/templates/` and embedded in `sdo` by its build script. Change the example, not a copy. What only some of a template's sites have is beside it, in `<template>-<deployment>/`, `<template>-<state>/` or `<template>-<look>/`, whose files go over the template's, but for those under `merge/`, which add to the TOML file of that name. Lines between `sdo-new: <names>` and `sdo-new: end` go only to a site for which one of those names was chosen, and a file that has nothing else is left out of the others. The links are to directories, except the example's `Cargo.toml`, which is linked as `manifest.toml`: cargo leaves a directory with a `Cargo.toml` out of the package.
- **The name of a site's package must not change how its code is formatted.** In the examples that are templates, the package's own crate is imported in a group of its own, and is not named in a line that is nearly full.
- **A route's file name is the truth of its address.** `sdo` writes the module of `[routes]` from the files alone, and puts right the address in a page that was moved, never the name. The names are TanStack Router's, and are read in `routes/name.rs` and nowhere else; askamastar's reference (`# Files`) is where they are described.
- **The module of the routes is `sdo`'s, and the files are somebody's.** A module that `sdo` did not write is refused, not overwritten. A build changes no other file; only `sdo dev` and `sdo routes` do, and then an empty file that is new, or the address in one that was moved.
- **The routes of a template of `sdo new` are what `sdo routes` writes,** which a test holds the examples to, and `mise run check` the sites.
- **`sdo upgrade` needs no `Sando.toml`, and reads what a repository has from its lockfiles.** Only what is locked from a registry is moved, so a path, a git or a patched dependency never is. A result that no application could use (no versions that go together, two of askama_datastar) is undone; one that does not compile is left to be finished. With nothing behind, it changes no file.
- **The changelog is published in the `sando` crate,** by the link `crates/sando/CHANGELOG.md`, since `sdo upgrade` reads a crate's changelog from where cargo unpacked it. askamastar, askama_datastar and koan-kit-web publish theirs too.
- **What `sdo new` writes passes its own `mise run check`** for every template and deployment, which `mise-tasks/new` proves with the site outside this repository. It is the only check of the files beside a template, which are in no example. An application is run as well: as a binary, as two on one Valkey, and as a Worker in Cloudflare's local runtime.

## Where things live

- `crates/sando/src/config/`: discovery, the schema, validation (`mod.rs`), placeholders and entries (`pattern.rs`), locales, catalogues and CLDR names (`i18n.rs`), tests (`tests.rs`).
- `crates/sando/src/build.rs`: `configure()` and the generated source.
- `crates/sando/src/listener.rs`: `listener()`.
- `crates/sando/src/assets.rs`: `Assets` and its service, over `assets/directory.rs` (what `sdo` published) and `assets/memory.rs` (what the program carries); `manifest.rs`: the manifest's name and shape, and how each name is cached.
- `crates/sando/src/pipeline/`: hashing and publishing (`mod.rs`), finding references in CSS and JSON (`rewrite.rs`), tests (`tests.rs`).
- `crates/sando-cli/src/`: `main.rs` (commands), `assets.rs` (staging, steps, publishing), `app.rs` (cargo build, launch, readiness, signals), `listen.rs` (`--addr`, `--port` and a port already taken), `new.rs` (`sdo new`), `build.rs` (what `sdo build` makes), `crawl.rs` (its crawl), `ahead.rs` (the pages that a binary or a Worker has drawn ahead), `headers.rs` (`_headers`), `upgrade.rs` (`sdo upgrade`).
- `crates/sando-cli/src/routes/`: `[routes]`. `name.rs` (a file's name as an address and a module), `scan.rs` (the routes in its text, by syn), `tree.rs` (the module that is written), `starter.rs` (what an empty file becomes), `mod.rs` (what may be changed, and what is wrong with the files together).
- `crates/sando-cli/src/dev/`: `sdo dev`. `mod.rs` (the session: sorting changes, builds, swaps, steps), `proxy.rs` (forwarding, injection, the event stream), `instance.rs` (one running app), `cargo.rs` (the debug build and its diagnostics), `watch.rs` (watching what git does not ignore), `literal.rs` (literal template edits), `page.rs` (the HTML it writes), `client.js` (the browser side) and `idiomorph.js` (vendored, 0BSD).
- `crates/sando-cli/tests/dev.rs`, `serve.rs`, `build.rs` and `upgrade.rs`: `sdo dev`, `sdo serve`, `sdo build` and `sdo upgrade`, end to end, the last against a registry in a directory; `dev.rs` copies the example into a package of its own to edit it, and has `sdo new` write the one whose routes it edits. An app `sdo` does not build is `tests/stub`: the test binary run again by `[app].command` as a static file server that can ignore a signal, record the one that stopped it, or quit after one request, so the tests need no other language installed. The standard puts end-to-end tests in a root `tests/`; a virtual workspace has no root package to hold them, so they sit with the binary they drive. The example builds into `target/e2e`, since the test's own cargo holds the workspace's target directory.
- `tasks/`: the mise tasks sites include from git (`dev`, `serve`, `build`), each only a call to `sdo`. This repository's own tasks are in `mise-tasks/`.
- `examples/axum/`: the example site, in Rust. `examples/datastar/`: the same site on askama-datastar and askama-gettext, whose `messages` step extracts the templates' messages into its catalogues under `sdo dev`. `examples/askamastar/`: a shared list on askamastar, `examples/minimal/`: one page on axum, and `examples/static/`: a prerendered site of askamastar's pages in several languages, with Tailwind. These three are the templates of `sdo new`; `mise run browser` edits what it makes of the first under `sdo dev` in Chrome. `examples/graphql/`: a website of askamastar's pages whose content comes from a GraphQL API, and in `api/` a pretend one, a package that the site knows only by its address and `schema.graphql`. `sdo dev` runs it as a step. `examples/go/`, `flask/` and `hono/`: the same site in Go, Python and TypeScript, each with its tools in its own `mise.toml`; `mise run examples` builds them with `sdo build` and checks `dist/`, in CI's `check` job and `mise run check`. They are not workspace members, which is why `members` names the Rust ones rather than a glob.
