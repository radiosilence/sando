# sando

A toolchain for server-rendered sites written in Rust with [askama](https://github.com/askama-rs/askama). It follows Vite's model rather than Next's: the app is an ordinary binary that serves HTTP, and `sdo` builds it, runs it and, in time, reloads it during development and crawls it into a static `dist/`. sando adds no route macros, handler traits or app struct; the app owns its router, handlers, templates and middleware.

## Why

A site that renders on request and also prerenders needs a development loop and one description of itself: its origin, its locales and their names, the paths to crawl, the steps that build its assets. Without a toolchain those end up spread across a justfile, a file server, a watcher and a hand-written locale table that drifts from the catalogues on disk. Frameworks that solve this (Leptos, Dioxus, Loco) bring their own app model; sando keeps the app a plain axum binary and puts the site's description in one file both the toolchain and the app read.

The design, the alternatives it rejects and the plan are in [#1](https://github.com/radiosilence/sando/issues/1).

## The contract

The app is any program that serves HTTP. `sdo` tells it where to listen and where its built assets are, and expects nothing else, so `sdo` works for a server written in anything; only the optional library is Rust.

| Variable | Meaning |
|---|---|
| `SANDO_ADDR` | The address to bind, such as `127.0.0.1:3000`. A socket passed by the [listenfd](https://github.com/mitsuhiko/listenfd) protocol (`LISTEN_FDS`) takes its place. |
| `SANDO_ASSETS` | The directory of built assets. |

`sdo` refuses to start when something already listens on the address, since that would answer for the app. It runs the app in a process group of its own with stdin from `/dev/null`, waits for `[app].ready` to answer 200 (asking on loopback when the address is `0.0.0.0` or `::`), and passes SIGINT, SIGTERM, SIGHUP and SIGQUIT on to the group. When the app exits, whatever it left in the group gets SIGTERM; when it fails readiness, the group gets SIGTERM and, ten seconds later, SIGKILL. A SIGKILL to `sdo` itself cannot be passed on, and leaves the app running.

## Commands

`sdo` finds `Sando.toml` by walking up from the current directory, as cargo finds `Cargo.toml`; `-C DIR` starts from another directory, as with `git -C`.

| Command | Does |
|---|---|
| `sdo check` | Validates `Sando.toml` and prints what it resolves to: the app, each locale's names, direction and prefix, and the expanded entries. |
| `sdo serve [--addr ADDR]` | Stages the assets, runs each step's `build`, builds the app in release mode and runs it on `--addr`, `[serve].addr` or `127.0.0.1:3000`. For running the production build locally; a deployment runs the app binary directly with the variables above. |
| `sdo completions SHELL` | Prints a completion script for bash, zsh, fish, elvish or PowerShell. |

`sdo dev` and `sdo build` are the next stage of the plan.

## Sando.toml

`Sando.toml` is also accepted as `sando.toml`; a directory with both is an error. It is read strictly: an unknown key fails with its path and line. Only `[ext.*]` is free-form, and the app that owns a table reads it strictly itself.

```toml
[site]
origin = "https://example.com"   # for canonical links and other URLs that leave the site

[app]
package = "hello"                # a cargo package, with `bin` when it has several;
ready = "/healthz"               # or `command` (and `build`) for a server in any language

[assets]
dir = "assets"                   # copied into the staging directory
fixed = ["robots.txt"]           # published under their own names

[i18n]
source = "en-GB"
prefix = "except-source"         # the source at /, the others at /{locale}/; or "all"
catalogues = "locales/{locale}/messages.po"
fuzzy = "skip"                   # or "serve"
locales = ["en-GB", "de-DE", "ar-EG", "dv-MV"]

[i18n.overrides."dv-MV"]         # for a locale CLDR's compiled data has no names for
name = "Divehi"
place = "Maldives"

[prerender]
entries = ["/{locale}/", "/robots.txt"]

[[steps]]                        # `{assets}` and $SANDO_ASSETS are the staging directory
name = "tailwind"
build = "tailwindcss --input styles/app.css --output {assets}/style.css --minify"

[ext.cv]                         # the app's own table
source = "content/cv.typ"
```

- **Placeholders** are `{locale}`, in entries and catalogues, and `{assets}`, in steps, where it becomes the staging directory as one single-quoted shell word; steps also get it as `$SANDO_ASSETS`. Braces after `$`, as in a shell's `${out}`, are never placeholders, and other braces, such as `{}` or an awk program's `{print}`, are left alone. Two cases fail as likely mistakes: `{assets}` or `{locale}` where the key does not take it, and a name within two edits of one, such as `{asset}`.
- **Locale codes** must be canonical BCP 47 (`en-GB`, not `en_GB` or `en-gb`), since each is a URL segment and a file name.
- **Catalogues** are checked against the locale list in both directions: a listed locale with no catalogue fails, and so does a catalogue whose locale is not listed. An entry beside the catalogues counts as one only when the pattern completed with its name is a file, so `messages.pot` or a README is not mistaken for a locale.
- **Names and direction** come from CLDR through ICU4X: the language's name in itself, the region's name in the same language, and the script's direction. A locale whose name the compiled data lacks fails with the override it needs.

## The library

```toml
[dependencies]
sando = "0.1"

[build-dependencies]
sando = { version = "0.1", features = ["build"] }
```

`build.rs`:

```rust
fn main() {
    if let Err(error) = sando::build::configure() {
        panic!("{error}");
    }
}
```

`sando::build::configure()` returns the project, whose `ext::<T>("name")` reads the app's own `[ext.name]` table into `T`.

`src/main.rs` then has the configuration as constants:

```rust
sando::include_config!(); // ORIGIN, SOURCE, LOCALES, FUZZY, ENTRIES

for locale in LOCALES {
    router = router.route(&locale.url("/"), get(/* … */));
}
axum::serve(sando::listener().await?, router).await?;
```

A constant exists only when `Sando.toml` sets what it holds, so code that uses `ORIGIN` against a configuration without `[site].origin` fails to compile. `examples/minimal` is a whole site.

Derivation runs only in the build script, and the display names it uses are ICU4X's unstable `icu_locale::names`, so sando pins ICU4X exactly. A change there costs sando a fix, never a running site a change.

## Installing

```sh
mise use github:radiosilence/sando   # a release's binary
cargo binstall sando-cli            # the same, through cargo
cargo install sando-cli             # built from source
```

The binary is `sdo`, since `sd` is a popular sed replacement and the `sdo` crate is an unrelated library.

Shell completions are generated by the binary, so they always match the installed version:

```sh
sdo completions zsh > ~/.zfunc/_sdo                                  # with ~/.zfunc on $fpath
sdo completions bash > ~/.local/share/bash-completion/completions/sdo
sdo completions fish > ~/.config/fish/completions/sdo.fish
```

## Layout

```
crates/sando/       the library: config (discovery, parsing, CLDR names), build (codegen), listener
crates/sando-cli/   the sdo binary; tests/ runs sdo serve on the example end to end
examples/minimal/   a site on sando, which the end-to-end tests build and serve
scripts/            changelog, versions and release
changelog.d/        changelog fragments (CHANGELOG.md is generated)
```

## Development

`just` lists the tasks. `just check` runs what CI runs short of the audit and release builds; `just fast` runs the checks that take seconds; `just dev` runs the example under `sdo serve`.

## Releasing

`just release patch|minor|major` (or the `Release` workflow) opens a `release-vX.Y.Z` pull request that bumps every version and cuts the changelog. Merging it is the release: CI builds `sdo` for Linux (x86_64 and aarch64, static musl) and macOS (aarch64, signed and notarised when the repository has the Apple signing secrets, otherwise unsigned), publishes `sando` and then `sando-cli` to crates.io when the repository has a crates.io token, and publishes the GitHub release with the archives attached. Tags are never pushed by hand. A version releases only once `CHANGELOG.md` has its `## <version>` section, which the release pull request writes: a push to main that changes the version without one fails, and a manual run without one releases nothing. The workspace sits at `0.0.0` until the first release, `just release minor`, makes it `0.1.0`.

## Licence

MIT or Apache 2.0, at your option.
