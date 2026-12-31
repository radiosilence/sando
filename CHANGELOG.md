# Changelog

## 0.14.4

### Internal

- **One formatting check before a push.** The Claude Code hook that ran before a push is gone, because hk's pre-push hook checks the formatting whoever pushes.

## 0.14.3

### Internal

- **Cargo dependencies updated.** `notify`, `tokio`.
- **Cargo dependencies updated.** `askamastar`.

## 0.14.2

### Internal

- **Renovate alone updates dependencies.** Dependabot opened the same updates beside it.

## 0.14.1

### Internal

- **askamastar 0.11.0.** From 0.10.0.

## 0.14.0

### Added

- **`sdo upgrade` says what moved.** It names each crate with both versions and where its releases describe what they change, whether or not the result compiles.

### Changed

- **What `sdo new` writes is on askamastar 0.10.** Going back shows a page as it was left, a row that moves within a long list keeps its tick and its text, and a form leads back to its page where the browser sends no `Referer`.

## 0.13.0

### Added

- **`sdo upgrade` moves a repository to the latest askamastar and sandō.** It takes askama_datastar, koan-kit-web and the pinned `sdo` with them, writes the router again, and checks that the result compiles. `--check` says what is behind.

### Internal

- **An issue is open while `main` is failing.** `main-red.yml` opens it when CI/CD fails there and closes it when it passes.

## 0.12.0

### Changed

- **A site of `sdo new` is on askamastar 0.9,** which moves the items of a list that change places and leaves open what somebody opened.

### Internal

- **Only `main` can publish to crates.io.** The publish job runs in a GitHub environment that no other branch may use.

## 0.11.0

### Added

- **`$.rs` is the page at every address below its folder.** What is left of the path is in its field `splat`.

### Changed

- **`not_found` answers for a page whose path cannot be read, too.** The router gives it to `nowhere`, which takes askamastar 0.8.

## 0.10.0

### Added

- **A site can be at a path of another.** `Assets::under("/shop")` has `href` lead there, and `sando::build::carry()`, with the features `build` and `pipeline`, builds the assets into a site that cargo alone compiles, as it does a dependency.

### Internal

- **The examples job runs the API that `examples/graphql` is drawn from.** Its pages are drawn as it is built.

## 0.9.1

### Fixed

- **The pages of an askamastar site are drawn ahead.** `sdo build` left every one of them to the app, since they vary by `datastar-request`, which says how a page is asked for and not by whom.

## 0.9.0

### Added

- **A binary or a Worker can carry the pages that are the same for everyone.** With `[prerender] enabled = true`, `sdo build` draws them ahead and leaves the rest to the app, which says of each page whether it can be. A binary serves its own by the layer `sando::prerendered(PRERENDERED)`; a Worker's go to `dist/`, for Cloudflare to serve in front of it.

## 0.8.0

### Added

- **A `layer` can take the router's state.** With `&Context` as its second argument it is given it, and `router()` takes it, so a pathless folder such as `_signed-in/` can look a session up for every route in it.

## 0.7.0

### Added

- **The router of an askamastar site is written from its files.** With `[routes]` in `Sando.toml`, a file in `src/routes/` is a page at the address that it is named for, in TanStack Router's names, and `sdo dev`, `sdo build` and the new `sdo routes` write `src/routes.rs` from them. An empty file becomes a page to start from, one that is moved gets the address of its new name, and `sdo check` fails if the router is not what the files say. The sites that `sdo new` writes from `askamastar` and `static` are laid out so. [Routes](https://github.com/radiosilence/sando#routes) has the rest.
- **An example of a website over a GraphQL API.** `examples/graphql` is a bookshop whose books come from another service. Each page has what it asks for beside its view, checked against the API's schema as the site compiles.

### Changed

- **A site of `sdo new` is on askamastar 0.7,** whose pages say whether a build can draw them ahead.
- **The `static` template has askamastar's pages.** A site that is written out as files is made as an application is, with typed links and a view for each page, and still sends the browser no script.

### Fixed

- **`_headers` leaves out a header that has no value.** Cloudflare refuses such a line.

## 0.6.1

### Added

- **`sdo new --look koan` draws a site with the kōan web kit.** Its colours and type are in a stylesheet compiled from the source of `koan-kit-web`, and an application's templates have its controls.
- **`sdo new --template minimal` writes a server on axum and askama with one page.** It is deployed as a binary, in a container or as a Cloudflare Worker, and `--look koan` gives it the kōan web kit alone.
- **`sdo dev` and `sdo serve` offer the next free port when theirs is taken.** Without a terminal to ask on they stop, and the error names that port. `sdo serve` finds out before it builds, not after.
- **`sdo dev` and `sdo serve` take `--port`,** and `--addr` takes what people type: `localhost:8080`, `:8080`, `0.0.0.0` or an address copied from a browser. What it leaves out is the address in `Sando.toml`, or `127.0.0.1:3000`.
- **A container site has a `kubernetes.yaml`,** with the site behind an Ingress and, for `--state redis`, a Valkey with a volume. `mise run image` takes the image's name from `IMAGE` and the processor it is for from `ARCH`. The README goes from `sdo new` to a site running on Cloudflare Workers or Kubernetes.

### Fixed

- **`sdo dev` builds in a large repository on macOS.** With about 800 directories or more to watch it had too many files open to start cargo, and stopped at "Bad file descriptor".
- **`sdo` notices an address taken by a wider or narrower one on macOS,** which lets `127.0.0.1:3000` be bound while another process listens on `0.0.0.0:3000`.
- **A second `sdo dev` for the same site is refused,** and the error gives the address of the first. On another port, it cleared and rewrote the assets that the first was serving.
- **A generated constant that a site does not use raises no warning.** Included in a private module, `EMBEDDED`, which 0.6.0 generates for every site, failed a site that denies warnings.
- **`sdo dev` serves a page whose app was stopped while sending it.** With `overlap = false` the page was a 503; the next instance is asked for it, as it was already for one that had no answer at all.

### Internal

- **The README states the released version.** `mise run versions` checks and sets both of its mentions of `sando`.

## 0.6.0

### Added

- **An askamastar example.** `examples/askamastar` is a list whose open pages keep themselves up to date, and `mise run browser` edits it under `sdo dev` in Chrome.
- **`[app].args` gives the package's binary its arguments,** in `sdo dev`, `sdo serve` and `sdo build`.
- **`[dev].overlap = false` runs one instance at a time.** For an app that binds a second port, locks its data or signs in somewhere once: `sdo dev` stops it before starting the next, and requests wait in between.
- **An app reads assets built into it.** `sando::Assets::load(EMBEDDED)` has those `sdo build` compiled in, and in any other build those in `SANDO_ASSETS`. `sando` compiles for `wasm32-unknown-unknown`.
- **`sdo build` makes one binary, or a Cloudflare Worker.** `[build].as`, or `--as`, is `pages`, `binary` or `worker`. A binary has its assets inside and needs nothing beside it; a Worker is compiled by worker-build, with its assets in `dist/` for Cloudflare to serve.
- **`[prerender].headers` writes `_headers`,** so that Cloudflare or Netlify serves the pages and assets with the headers the app answered with.
- **`[prerender].not_found` writes a `404.html`** from the page the app answers with for an address it does not have, one for each locale if the path names `{locale}`.
- **`sdo new`.** Writes a site to start from, an application on askamastar or a static site with Tailwind and gettext, set up to be deployed as one binary, as files, in a container or on Cloudflare Workers.
- **A static example.** `examples/static` is a site to prerender, in three languages, with its stylesheet from Tailwind and a page for addresses that are not there.
- **Applications on Workers, in containers, and as several processes.** `sdo new --template askamastar` takes `--deploy workers`, for a site that runs in one Durable Object and keeps its state there; `--deploy container`, for an image of the server alone with a `compose.yaml` that runs it; and `--state redis`, for one that several processes serve from a Redis or a Valkey, each telling its own open pages what the others change.

### Changed

- **`sando::Assets::dir` returns an `Option`,** since assets built into the program are in no directory.

### Fixed

- **`sdo dev` works with askamastar.** Its overlay stays when Datastar patches the whole page, so a build error no longer vanishes at the next live update, and an element under `askamastar::keep` is left alone by a rebuild.
- **A file named in `[dev].watch` from outside the site is watched.** A directory was, but a change to a single file did nothing.
- **`sdo dev` takes no notice of a file that comes and goes within a moment,** such as the temporary one that `ln -sfn` makes beside the link, which had a step run without end. A step whose lasting output matches its own `on` still runs again.

### Internal

- **Pull requests run the checks on Linux and build nothing.** The crates are packaged and `sdo` is built for every platform on pushes to main that change the code.
- **Dependencies are updated.** Every crate moves to its newest compatible release that is at least three days old.
- **Pull requests skip the security audit.** Pull requests run formatting, lint and tests; the security audit runs on `main`.
- **Git hooks shared from repo-tools.** `hk.pkl` replaces `lefthook.yml` and amends the hooks every Rust repository uses, so a fix to them reaches this one without a pull request. Commits now set unstaged changes aside while formatting, and check staged workflows and scripts with actionlint and shellcheck. Run `mise run setup:hooks` to install them.

## 0.5.1

### Added

- **`dev`, `serve` and `build` as mise tasks.** A site includes `tasks/` from this repository and gets the same commands under `mise run` as every other project, without a copy of its own.

### Internal

- **Shared release tasks.** `changelog`, `release` and a new `unreleased` (what is waiting to be released; exit 1 when nothing is) come from radiosilence/repo-tools at a pinned commit, in place of copies that had drifted.
- **Shared tasks from repo-tools' main.** `changelog`, `unreleased`, `release`, `fmt`, `audit` and `setup:hooks` come from radiosilence/repo-tools as a whole directory, so new shared tasks arrive without a change here; a task of the same name here still wins.

## 0.5.0

### Added

- **`[dev].watch` names what the app reads from outside the site.** `sdo dev` restarts the app when one changes, as for a file beside `Sando.toml`; a file named there is watched alone, not the directory it is in.
- **`[prerender].skip` names paths the crawl does not follow**, for links only the running app answers, such as a demo's endpoints.

### Changed

- **sandō is written with its macron** wherever it names the project; identifiers such as the crate names and `Sando.toml` keep the ASCII spelling.

### Fixed

- **A page whose path names an HTML file is written at that path.** `/privacy.html` was written as `privacy.html/index.html`, which a static host does not answer.
- **The crawl reads links from tags alone.** Markup shown as text in a code sample, a comment or a script was followed as a link.

## 0.4.0

### Added

- **A Datastar and gettext example.** `examples/datastar` is the site on askama-datastar and askama-gettext; under `sdo dev` a step extracts the templates' messages into the catalogues, which the restarted app loads.

### Internal

- **The `sdo dev` test of an app it does not build waits for the current status lines.** It waited for `sdo: serving`, which is no longer printed, and timed out.

## 0.3.0

### Added

- **Examples in Go, Python and TypeScript.** The example site written with Go's standard library, with Flask and gunicorn, and with Hono on Node, each with a README covering its setup, and a section of the README on what an app in another language does for `sdo` and what `sdo dev` does for it. A literal edit to a Jinja or Go template shows before the restart, as with askama. The end-to-end tests no longer need Python.

### Changed

- **Output in cargo's form.** Each line sdo writes is a verb and what it is about, green on a terminal, with `warning:` and `error:` for the rest; what a step or the app writes carries its name. Under `sdo dev`, cargo's own lines show for the first build and when a build fails.

## 0.2.1

### Internal

- **Cargo dependencies updated.** `cargo update` moves the lockfile to the newest compatible releases, including rustls 0.23.48.

## 0.2.0

### Added

- **`sdo dev`.** Builds the app in debug mode behind a proxy and brings each change into the open pages in place: the page fetches itself again and morphs the result in, keeping scroll position, form state and Datastar's signals. A literal template edit shows before the rebuild, a file cargo does not compile restarts the app from the same binary, assets republish without a restart, and a failed build leaves the last good app serving with the error shown over the page. `[dev].addr` sets its address; `[dev].restart` is removed, since it is no longer needed.

## 0.1.2

### Changed

- **mimalloc.** The binary now uses mimalloc as its global allocator, which is faster than the system allocator under concurrent load and returns freed memory to the system.

## 0.1.1

### Added

- **Shell completions and `-C`.** `sdo completions <shell>` prints a completion script for bash, zsh, fish, elvish or PowerShell, generated from the binary so it matches the installed version. `-C DIR` runs any command as if started in `DIR`. Help is coloured as cargo's is and ends with examples.

### Changed

- **Releases publish to crates.io through trusted publishing, and sign the macOS binary.** The crates job takes a short-lived token from crates.io over OIDC rather than a stored `CARGO_REGISTRY_TOKEN`, so no registry credential lives in the repository. With the Apple secrets in place, a release again fails rather than ship an unsigned macOS `sdo`.

## 0.1.0

### Added

- **sandō and sdo, first stage.** `Sando.toml` is found by walking up, read strictly and resolved once for both `sdo` and an app's build script: locales checked against their catalogues, names and direction derived from CLDR with overrides for what it lacks, and entries expanded per locale. `sando::build::configure()` writes the result as constants for `sando::include_config!()`, `sando::listener()` binds where `sdo` says, `sdo check` shows what a configuration resolves to, and `sdo serve` builds the assets and the app in release mode and runs it.
- **`sdo build`, hashed assets and `sando::Assets`.** Assets are published under content-hashed names with the references between them rewritten, the app finds them through `sando::Assets`, and `sdo build` crawls the running app into `dist/`.

### Changed

- **A release needs only `RELEASE_TOKEN`.** Without the Apple signing secrets the macOS `sdo` is published unsigned with a warning; installs through mise, cargo-binstall or curl are unaffected, and a browser download needs `xattr -d com.apple.quarantine sdo`. Without `CARGO_REGISTRY_TOKEN` crates.io is skipped with a warning and the GitHub release carries the binaries alone. Adding either secret turns its step on with no other change.

### Fixed

- **Review fixes for sdo serve and Sando.toml.** `sdo serve` refuses an address already in use, gives the app `/dev/null` as stdin, probes loopback for an unspecified address, forwards SIGHUP and SIGQUIT, and stops the whole process group on exit or readiness failure; `{assets}` is shell-quoted and steps get `SANDO_ASSETS`; braces after `$` and unknown names are no longer placeholders; files beside the catalogues are not mistaken for locales; a symlinked `Sando.toml` is found; `site.origin` must be a bare origin; and a version releases only with its changelog section.
