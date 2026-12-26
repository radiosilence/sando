# sandō

A toolchain for server-rendered sites, written for Rust and [askama](https://github.com/askama-rs/askama) and usable with a server in any language. It follows Vite's model rather than Next's: the app is an ordinary program that serves HTTP, and `sdo` runs it, brings every change into the open page in place during development, and builds it to be deployed: crawled into static pages, as one binary, or as a Cloudflare Worker. sandō adds no route macros, handler traits or app struct; the app owns its router, handlers, templates and middleware. For a site on [askamastar](https://askamastar.radiosilence.dev) it can write the router from the files that the pages are in ([Routes](#routes)).

## Why

A site that renders on request and also prerenders needs a development loop and one description of itself: its origin, its locales and their names, the paths to crawl, the steps that build its assets. Without a toolchain those end up spread across a mise-tasks/, a file server, a watcher and a hand-written locale table that drifts from the catalogues on disk. Frameworks that solve this (Leptos, Dioxus, Loco) bring their own app model; sandō keeps the app a plain axum binary and puts the site's description in one file both the toolchain and the app read.

The design, the alternatives it rejects and the plan are in [#1](https://github.com/radiosilence/sando/issues/1).

## Starting a site

```sh
mise exec github:radiosilence/sando -- sdo new
```

`sdo new` asks where the site goes, what it is and how it will be deployed, writes it, and says what to run next. Every question has a flag. Given a directory, a template and a deployment it asks nothing, and without a terminal it names the one that is missing:

```sh
sdo new shop --template askamastar --deploy workers
sdo new pages --template static --deploy files --locales en-GB,fr-FR
sdo new kiosk --template minimal --deploy binary --look koan
```

| Template | What it is | `--deploy` |
|---|---|---|
| `askamastar` | An application on [askamastar](https://askamastar.radiosilence.dev): a list whose open pages keep themselves up to date. All that keeps the list is in `src/items.rs`. | `binary`: the server as one file, with its assets inside<br>`container`: an image of that file alone, with a `compose.yaml` and a `kubernetes.yaml` that run it<br>`workers`: the whole site in one Durable Object on Cloudflare Workers |
| `minimal` | A server on axum and askama: one page with a form, to grow into anything | the same, but that on Workers it is a Worker alone, which keeps nothing |
| `static` | A site written out as files: askamastar's pages without its script, a language or several through gettext, and Tailwind | `files`: `dist/`, for any static host<br>`container`: an image of it on nano-web, with a `kubernetes.yaml`<br>`workers`: static assets on Cloudflare Workers |

Where an application keeps its state follows from how it runs, since each open page has to be told of a change wherever it was made:

| It runs as | Its state is in | Flags |
|---|---|---|
| One process | Memory, or whatever the site puts in its place | `--deploy binary` or `container` |
| Several, or one that is replaced without a gap | Redis or Valkey, which also carries what changed from each process to the others | the same with `--state redis` |
| A Cloudflare Worker | The SQLite of the Durable Object that the site runs in | `--deploy workers` |

`--look koan` draws any of them with [koan-kit-web](https://crates.io/crates/koan-kit-web), the kōan web kit: its colours and type, in a stylesheet that Tailwind compiles from the crate's source, and in an application its controls. Without it a site has a short stylesheet of its own. With `--template minimal` it is the kit and nothing else, and with `askamastar` the two together.

The pages of `askamastar` and `static` are in `src/routes/`, each in the file that is named for its address, and `sdo` writes the router: an empty `src/routes/about.rs` is a page at `/about` as soon as it is there ([Routes](#routes)).

Every template has `mise.toml` with its tools and its `dev`, `build` and `check` tasks, security headers with a test of them, and a README that says what is where. The files are the site's own: nothing in it knows that it was generated, and it depends on `sando` as any other site does.

A template is an example in this repository, `examples/askamastar`, `examples/minimal` or `examples/static`, which CI builds, and what `sdo new` writes from it is built and checked outside the repository by `mise run new`.

### On Cloudflare Workers

```sh
mise exec github:radiosilence/sando -- sdo new shop --template askamastar --deploy workers
cd shop
mise install                    # the tools, wrangler among them
mise run dev                    # http://127.0.0.1:3000, with every change shown in the open pages
mise run preview                # as Cloudflare will run it, on this machine and without an account
mise exec -- wrangler login     # once
mise run deploy                 # prints https://shop.<your subdomain>.workers.dev
```

The free plan is enough. It has the Durable Object that the site runs in and keeps its state in, and refuses what is over its daily limits rather than charging for it.

### On Kubernetes

```sh
mise exec github:radiosilence/sando -- sdo new shop --template askamastar --deploy container --state redis
cd shop
mise install
mise run dev
mise run up                     # the image under Docker Compose, on http://127.0.0.1:3000
IMAGE=ghcr.io/you/shop:1 ARCH=x86_64 mise run image
docker push ghcr.io/you/shop:1
$EDITOR kubernetes.yaml         # set `image` to that, and `host` to the site's address
kubectl apply --filename kubernetes.yaml
```

`ARCH` is the processor of the cluster's nodes, `x86_64` or `aarch64`, and this machine's unless it is given. The cluster has to be able to pull the image: what is pushed to ghcr.io is private until its package is made public, and needs a [pull secret](https://kubernetes.io/docs/tasks/configure-pod-container/pull-image-private-registry/).

`kubernetes.yaml` has two of the server, a Valkey with a volume for what the site keeps, and an Ingress of the cluster's default class, without `tls`, since where certificates come from is the cluster's to say. No request is dropped while a new version takes over. It needs Kubernetes 1.30.

Without `--state redis` the site keeps its state in memory, and runs as one server with no Valkey, which stops before a new version starts. The `minimal` and `static` templates have a `kubernetes.yaml` too, with two servers and nothing to keep.

## The contract

The app is any program that serves HTTP. `sdo` tells it where to listen and where its built assets are, and expects nothing else, so `sdo` works for a server written in anything; only the optional library is Rust.

| Variable | Meaning |
|---|---|
| `SANDO_ADDR` | The address to bind, such as `127.0.0.1:3000`. A socket passed by the [listenfd](https://github.com/mitsuhiko/listenfd) protocol (`LISTEN_FDS`) takes its place. |
| `SANDO_ASSETS` | The directory of published assets and their manifest (below). |

An app in another language uses them as [Other languages](#other-languages) describes, and `examples/` has the same site in Rust, Go, Python and TypeScript, in Rust again with Datastar and gettext, the three sites that `sdo new` starts from, and a website whose content comes from a GraphQL API.

When something already listens on the address, which would answer for the app, `sdo` offers the next free port on a terminal; anywhere else it stops, and the error names that port. It runs the app in a process group of its own with stdin from `/dev/null`, waits for `[app].ready` to answer 200 (asking on loopback when the address is `0.0.0.0` or `::`), and passes SIGINT, SIGTERM, SIGHUP and SIGQUIT on to the group. When the app exits, whatever it left in the group gets SIGTERM; when it fails readiness, the group gets SIGTERM and, ten seconds later, SIGKILL. A SIGKILL to `sdo` itself cannot be passed on, and leaves the app running.

## Commands

`sdo` finds `Sando.toml` by walking up from the current directory, as cargo finds `Cargo.toml`; `-C DIR` starts from another directory, as with `git -C`. Its own lines read like cargo's, a verb and then what it is about, and every line a step or the app writes carries the step's or the app's name, so it is clear whose a line is.

| Command | Does |
|---|---|
| `sdo new [DIR]` | Writes a new site ([Starting a site](#starting-a-site)). |
| `sdo dev [--port PORT] [--addr ADDR]` | Builds the app in debug mode and runs it behind a proxy on `[dev].addr` or `127.0.0.1:3000`, bringing each change into the open pages (below). |
| `sdo check` | Validates `Sando.toml` and prints what it resolves to: the app, each locale's names, direction and prefix, and the expanded entries. It fails if the router of `[routes]` is not what its files say. |
| `sdo routes [DIR]... [--check]` | Writes that router, and lists every address with its file and what answers there ([Routes](#routes)). |
| `sdo upgrade [--check]` | Moves a repository to the latest askamastar, askama_datastar, koan-kit-web, sando and `sdo`, and checks that it compiles ([Upgrading](#upgrading)). |
| `sdo build [--as KIND]` | Publishes the assets, builds the app in release mode and makes what is deployed, in `dist/` beside `Sando.toml`: `pages`, by running it and crawling it (below), or a `binary` or a `worker` ([Deploying](#deploying)). `--as` is over `[build].as`. |
| `sdo serve [--port PORT] [--addr ADDR]` | Publishes the assets, builds the app in release mode and runs it on `[serve].addr` or `127.0.0.1:3000`. For running the production build locally; a deployment runs the app binary directly with the variables above. |
| `sdo completions SHELL` | Prints a completion script for bash, zsh, fish, elvish or PowerShell. |

`--addr` is over the address in `Sando.toml`, and `--port` over the port of either. What `--addr` leaves out is the configured one, so `:8080` changes the port alone and does not open the site to the network. `localhost` is `127.0.0.1`, and a leading `http://` is ignored.

## Developing

One `sdo dev` runs for a site at a time, since a second would write to the same directories: it stops, and the error gives the address of the first.

`sdo dev` holds the port and runs the app on a private one behind it. On a change it builds and starts a new instance beside the running one and switches once the new one answers `[app].ready`, so a page never meets a refused connection, and a failed build or an app that fails to start leaves the last good one serving, with the error shown over the page. An app that cannot run beside itself, because it binds a second port, locks its data or signs in somewhere that allows it once, sets `[dev].overlap = false`: the old instance is stopped before the new one starts, its event streams and WebSockets are closed so that it need not wait for them, and requests wait in between. A build that fails still leaves the old one serving, but an app that fails to start leaves none. The design and the alternatives are in [#12](https://github.com/radiosilence/sando/issues/12).

| Change | What happens |
|---|---|
| A template edit that changes only literal text: a class, some copy, a wrapper element | Shown at once, patched into the pages the running app renders, while cargo rebuilds. askama copies literal text into its output byte for byte, which is what makes the patch safe; the rebuilt app's own render replaces it. |
| Anything cargo compiles: Rust, templates, `Sando.toml` | Rebuilt, started, switched to. `sdo` also reads `Sando.toml` again itself, restaging the assets and restarting the steps. |
| Any other file that git does not ignore, beside `Sando.toml`, in the app's package or in a package it depends on by path (wherever that is): Typst or Markdown read at startup, catalogues, fonts | cargo reports nothing to compile, so the app is restarted from the same binary. No list of the files an app reads is needed. An app run by `[app].command` has no cargo to ask, and is rebuilt and restarted. |
| A file among those of `[routes]` | The router is written first ([Routes](#routes)), and then it is as for anything cargo compiles. |
| An asset, or what a step writes into the staging directory | Republished; no restart. `sando::Assets` re-reads the manifest in a debug build. |
| A file or directory in `[dev].watch`: content the app reads from outside the site, such as documentation elsewhere in the repository | The app is restarted, as for a file beside `Sando.toml`. A file named there is watched alone, not the directory it is in. |
| A file matching a step's `on` | The step's `dev` command runs; a `watch` command runs for the whole session and sees it itself. The file is the step's, so when cargo compiles nothing for it the app is left running. |

While cargo builds, a bar sweeps across the top of each open page and a badge in its corner says so. Every change ends the same way in the browser. The proxy injects a script into each HTML document, and on a change the page fetches its own URL again and morphs the result into what is on screen with [idiomorph](https://github.com/bigskysoftware/idiomorph), as Next refreshes server components. Scroll position, what a person has typed, ticked, chosen and opened, values Datastar binds, and Datastar's signals survive; a field nobody touched, a hidden one above all, takes the new render's value. Datastar's `data-ignore-morph` and `data-preserve-attr` are honoured, and so is what [askamastar](https://askamastar.radiosilence.dev) keeps with `keep()`. A changed stylesheet loads beside the old one before the old is removed, so the page never flashes unstyled. A changed script reloads the page, since a running one cannot be swapped. A page a form's submission rendered is left as it is, since fetching its URL again would not render it. A document that is not HTML, such as a PDF opened in a tab, is shown in a frame that reloads.

The script and its event stream are same-origin, under `/_sando/`, which the proxy keeps for itself, so a policy of `script-src 'self'` and `connect-src 'self'` admits them. One tab holds the event stream and passes it to the others, since a browser opens at most six HTTP/1.1 connections to a host and every stream holds one. The proxy asks the app for uncompressed responses so it can inject the script, passes `text/event-stream` responses and upgraded connections (WebSockets) through as they arrive, leaves a response to a Datastar request (`datastar-request`) as it is, and sends a request without a body again when the instance it reached was stopped by a swap. `sdo build` crawls the app directly, so nothing of this reaches `dist/`.

A step's `watch` command gets a stdin that is never written and closes when `sdo` exits, so a tool that stops on a closed stdin, as Tailwind's watch mode does, stops with `sdo` even when `sdo` is killed. `sdo dev` publishes into `target/sando/dev/`, so `sdo build` run beside it cannot empty the directory its app reads, and adds to it rather than starting afresh, so the app finds every file its last-read manifest names.

A rebuild is mostly linking. With these settings blit, the first site on sandō, rebuilds in about 1.7 s rather than 3.6 s and starts in 0.12 s rather than 2.3 s, which makes restarting for content nearly free; the cost is a longer first build:

```toml
[profile.dev]
debug = "line-tables-only"

[profile.dev.package."*"]
opt-level = 2
```

## Routes

With a `[routes]` table in `Sando.toml`, `sdo` writes the router of an askamastar site from the files of its pages, as TanStack Router does. A file in `src/routes/` is named for the address of its page, and `src/routes.rs`, beside that directory, is the module of them all, with a `router()` that has every route in them:

| File | What it is |
|---|---|
| `index.rs` | The page at `/` |
| `books/$slug.rs` or `books.$slug.rs` | The page at `/books/{slug}` |
| `files/$.rs` | The page at every address below `/files`, with what is left of it in `splat` |
| `books/$slug/-actions.rs` | More of that page, as what its forms do, at no address of its own |
| `_signed-in.rs` | What is around the pages in `_signed-in/`, which is in no address |
| `__root.rs` | What every page has around it, what a page is loaded from, and in `not_found` what is said where there is none |

```
$ sdo routes
GET   /                   index.rs           List
POST  /items              index/-actions.rs  add
POST  /items/{id}/tick    index/-actions.rs  tick
```

The other names, and what a file has in it, are in [askamastar's reference](https://docs.rs/askamastar/latest/askamastar/reference/index.html#files).

- **A `pub fn layer` in a file is around its routes and those in its folder,** so the pages in `_signed-in/` are refused to a stranger by where they are. It takes the router and gives it back with a layer on it. One that needs the application's state takes `&Context` second, and so does `router()` then.
- **`sdo dev` writes the router at every change.** A new file that is empty becomes a page at the address of its name, with a template, in the site's layout where that is as `sdo new` writes it. A page whose file is moved gets the address of its new name, and so does what is under its old one in the files beside it.
- **`sdo build` and `sdo serve` write the router and no other file,** and `sdo check` writes nothing: it fails if the router is not what the files say. A site runs it in CI, since rustc passes over a file that nothing names.
- **`sdo routes` does once what `sdo dev` does.** It takes directories of routes as well, for a repository that has some without a `Sando.toml`, and writes nothing with `--check`.
- **What does not make a router is an error with its file and line:** two files for one address, a `$.rs` beside a `$slug`, which axum cannot tell apart, a route that is not under the address of its file, one that nothing answers, a `layer` that is not `pub`.
- **The router is committed,** so cargo and an editor need no `sdo`. A merge conflict in it is settled by `sdo routes`.

## Assets

`sdo build` and `sdo serve` copy `[assets].dir` into a staging directory, run each step's `build` there, and publish everything staged into the directory the app gets as `SANDO_ASSETS`:

- **Every asset is published as `name.hash.ext`**, where the hash is the first four bytes of the SHA-256 of the published bytes, so a URL names one version and can be cached for a year. `[assets].fixed` lists those published under their own names because something outside the site asks for them by name: `favicon.ico`, `robots.txt`.
- **References between assets are rewritten** before the referring file is hashed: `url()` and `@import` in a stylesheet, and the strings in a web manifest (`*.webmanifest`, `manifest.json`). A reference counts when it names a staged file by a root path, a relative path or a URL on `[site].origin`; only its file name changes, so its form, query and fragment stay as written, and a reference to anything else is left alone. A stylesheet's name therefore changes when a font it names changes.
- **`sando-manifest.json`** in the published directory maps each source path to its published path. Only published names are served, so neither the manifest nor a source name answers.

Steps write sources and the app reads published names, so they are separate directories under `target/sando/` and a step that runs again never finds a published file among its inputs.

## Prerendering

As `pages`, which it does unless told otherwise, `sdo build` crawls the running app over HTTP from `/` and every `[prerender].entries` path, so `dist/` is exactly what the deployed server answers, headers and middleware included. Everything in it comes from the crawl: `dist/` is cleared first.

- **Links are followed** from HTML (`href`, `src`, `srcset`, `poster`, and a meta's `content`, which carries Open Graph URLs), stylesheets (`url()`, `@import`) and JSON responses such as a web manifest (strings that are paths, and relative `src` and `start_url`). Only the app's own paths are followed: root paths, relative paths and absolute URLs on `[site].origin`.
- **An HTML response is a page**, written as `<path>/index.html`; anything else is written at its path. `/cv` and `/cv/` are one page, fetched as first found.
- **Links are read from tags alone**, so markup shown as text in a code sample, a comment or a script is not followed.
- **`[prerender].skip`** lists path prefixes the crawl does not follow, for links only the running app can answer, such as a demo's endpoints.
- **A page whose path names an HTML file**, such as `/privacy.html`, is written at that path, since a static host answers it with the file.
- **Any status but 200 fails the build**, redirects included, since a static host would answer the path with a file. The crawl finishes first and lists each such path with the page that linked it. An entry is fetched like a link, so an entry that does not answer fails too.
- **`[prerender].not_found`** is the exception: a path the app answers with its page for an address it does not have, and with 404. The page is written as `404.html`, which static hosts serve for whatever is not there, in that path's directory: `/{locale}/404` gives each locale its own.
- **`[prerender].headers = true`** writes `_headers`, which has Cloudflare or Netlify answer with the headers the app did: a policy set by its middleware, and the year that `sando::Assets` allows a hashed name. Another host would serve the file as it is, so it is off unless asked for. The build fails where Cloudflare would pass over part of it: more than 100 rules, or a line of more than 2,000 characters.
- **The app is stopped with SIGINT** once the crawl is done. SIGTERM asks a service to drain, and one following the kōan standard serves on for several seconds while an ingress drops it, which a finished crawl has no use for; Ctrl-C skips that. An app still running ten seconds later gets SIGTERM, and ten seconds after that, SIGKILL.

sandō cannot list an app's routes, so it cannot fail on a route nothing links. A site that wants that guarantee lists its routes as entries (`/{locale}/cv`).

### Some of the pages

A site with pages that differ by who asks, or that change, is deployed as a `binary` or a `worker`, which draws each page as it is asked for. `[prerender] enabled = true` has the build draw the others ahead: they are then there sooner, and also while what the app reads from is not.

`sdo build` runs the app and goes from page to page as above, asking for each with the header `sando-prerender: true`. The app answers `true` in the same header for a page that is the same for everyone until the next build. For any other it says nothing, or why not:

- **[askamastar](https://docs.rs/askamastar/latest/askamastar/reference/index.html#prerendering) answers by itself**, from what it knows of a page. In axum it is a header on the response, `[(sando::manifest::PRERENDER, "true")]`, as in `examples/axum`.
- **Whatever else says that a page is somebody's leaves it to the app**: a cookie that is set, a `cache-control` of `private` or `no-store`, or a `vary` by more than the encoding and `datastar-request`. A page that answers Datastar with something other than itself is not to say `true`. So does any status but 200. The build lists each page that is left, with the reason.
- **A page that the app fails to draw**, with a 5xx, fails the build.
- **`skip`** leaves a page to the app whatever it says.

A binary carries its pages, and serves them by a layer, which goes around the rest of the app and does nothing in any other build:

```rust
let app = router.layer(sando::prerendered(PRERENDERED));
```

The build fails without it. It also has to be able to run the binary, so one for another system or processor is built there. The page is answered with the headers that the app gave it, and an address with a search goes to the app. A Worker needs no layer: its pages go to `dist/` with the assets, for Cloudflare to serve before the Worker is asked, whatever the search. The app that is run for them is the package's binary, which `sdo dev` runs.

## Deploying

`[build].as` in `Sando.toml` says what the site is deployed as, and `sdo build` makes that.

**`pages`**, the default, is the files the crawl wrote, which any static host serves. [nano-web](https://github.com/radiosilence/nano-web) serves them from memory, compressed ahead of time: an image `FROM ghcr.io/radiosilence/nano-web` with `dist/` copied into `/public`. Cloudflare Workers serves them with no Worker script, and does not charge for the requests:

```toml
# wrangler.toml
name = "site"
compatibility_date = "2026-12-01"

[assets]
directory = "dist"
not_found_handling = "404-page"    # with [prerender].not_found
```

**`binary`** is the app as one file, `dist/<name>`, with its published assets inside. It needs `SANDO_ADDR`, or a socket passed by `LISTEN_FDS`, and nothing beside it. cargo compiles it for whatever `CARGO_BUILD_TARGET` or `.cargo/config.toml` names, so one for a `FROM scratch` image takes `CARGO_BUILD_TARGET=x86_64-unknown-linux-musl`.

**`worker`** is the app as a Cloudflare Worker, compiled by [worker-build](https://crates.io/crates/worker-build) into `build/` in the app's package, and its published assets in `dist/`, with a `_headers` that caches them as `sando::Assets` does. Cloudflare serves the assets, and passes the Worker the rest, so an asset has none of the headers that the app sets. A `_headers` listed in `[assets].fixed` is added to the one written, and can give them:

```toml
# wrangler.toml
name = "site"
main = "build/index.js"
compatibility_date = "2026-12-01"

[assets]
directory = "dist"
```

A Worker has no socket to bind, so its library has a `fetch` handler over the router, beside the `main.rs` that `sdo dev` runs. `sando` compiles for it, without `listener()`. `sdo new --template askamastar --deploy workers` writes a site that has both.

The app reads its assets with `sando::Assets::load(EMBEDDED)` for the last two ([The library](#the-library)), and `binary` fails if the program does not carry them. `worker` only warns, since one whose pages link nothing but `[assets].fixed` files, which Cloudflare serves by the names they have, works without. An app in another language is deployed as it is run: with `SANDO_ADDR`, and with `SANDO_ASSETS` naming a copy of the assets that `sdo serve` published into `target/sando/public/`.

### Inside another site

A site can be at a path of another, as one more router. The other has it as a dependency, which cargo alone compiles, so its build script calls `sando::build::carry()` in place of `configure()`: that publishes `[assets].dir` itself and has `EMBEDDED` carry it, for a site with no `[[steps]]` that make assets. `Assets::under("/shop")` then has `href` lead there, for a router that is nested at `/shop`. `examples/graphql` does both, by its feature `carried` and its function `under`, and [askamastar's site](https://askamastar.radiosilence.dev/bookshop/) has it.

## Sando.toml

`Sando.toml` is also accepted as `sando.toml`; a directory with both is an error. It is read strictly: an unknown key fails with its path and line. Only `[ext.*]` is free-form, and the app that owns a table reads it strictly itself.

```toml
[site]
origin = "https://example.com"   # for canonical links and other URLs that leave the site

[app]
package = "hello"                # a cargo package, with `bin` when it has several;
ready = "/healthz"               # or `command` (and `build`) for a server in any language
args = ["--headless"]            # what the package's binary is run with

[routes]                         # an askamastar site's, whose router `sdo` writes
dir = "src/routes"               # the default; the router is src/routes.rs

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

[build]
as = "pages"                     # what `sdo build` makes; or "binary" or "worker"

[prerender]
enabled = true                   # draw what is alike for everyone ahead, in a binary or a worker
entries = ["/{locale}/", "/robots.txt"]
skip = ["/stub/"]                # links the crawl does not follow
not_found = "/{locale}/404"      # answers 404; its page is written as 404.html
headers = true                   # write _headers, for Cloudflare or Netlify

[[steps]]                        # `{assets}` and $SANDO_ASSETS are the staging directory
name = "tailwind"
build = "tailwindcss --input styles/app.css --output {assets}/style.css --minify"
watch = "tailwindcss --input styles/app.css --output {assets}/style.css --watch"
on = ["styles/**"]                # its inputs: a change runs no restart of the app

[[steps]]
name = "messages"
dev = "cargo run --quiet --bin extract"   # run by sdo dev when a file matching `on` changes
on = ["templates/**"]

[dev]
addr = "127.0.0.1:3000"
watch = ["../docs"]              # read by the app, outside the site: restarts it on a change
overlap = false                  # stop the running app before starting the next (default true)

[ext.cv]                         # the app's own table
source = "content/cv.typ"
```

- **Placeholders** are `{locale}`, in entries, `not_found` and catalogues, and `{assets}`, in steps, where it becomes the staging directory as one single-quoted shell word; steps also get it as `$SANDO_ASSETS`. Braces after `$`, as in a shell's `${out}`, are never placeholders, and other braces, such as `{}` or an awk program's `{print}`, are left alone. Two cases fail as likely mistakes: `{assets}` or `{locale}` where the key does not take it, and a name within two edits of one, such as `{asset}`.
- **Locale codes** must be canonical BCP 47 (`en-GB`, not `en_GB` or `en-gb`), since each is a URL segment and a file name.
- **Catalogues** are checked against the locale list in both directions: a listed locale with no catalogue fails, and so does a catalogue whose locale is not listed. An entry beside the catalogues counts as one only when the pattern completed with its name is a file, so `messages.pot` or a README is not mistaken for a locale.
- **Names and direction** come from CLDR through ICU4X: the language's name in itself, the region's name in the same language, and the script's direction. A locale whose name the compiled data lacks fails with the override it needs.

## The library

```toml
[dependencies]
sando = "0.12"

[build-dependencies]
sando = { version = "0.12", features = ["build"] }
```

The default feature is `listener`; `assets` adds `sando::Assets`.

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
sando::include_config!(); // ORIGIN, SOURCE, LOCALES, FUZZY, ENTRIES, EMBEDDED, PRERENDERED

for locale in LOCALES {
    router = router.route(&locale.url("/"), get(/* … */));
}
axum::serve(sando::listener().await?, router).await?;
```

`sando::Assets::load(EMBEDDED)` is the assets built into the program, which only `sdo build --as binary` or `worker` does, and in any other build those in the directory `SANDO_ASSETS`. `href("style.css")` returns `/style.1a2b3c4d.css` and panics, listing the names it has, on a name it does not, since templates name assets as literals. `service()` is a tower service serving the published names: a hashed one with `public, max-age=31536000, immutable`, a fixed one for an hour, anything else 404.

```rust
let assets = sando::Assets::load(EMBEDDED)?;
let stylesheet = assets.href("style.css");
let app = router.fallback_service(assets.service());
```

A debug build reads the manifest again when it changes, which is what lets `sdo dev` publish a stylesheet under a new name without restarting the app.

A constant exists only when `Sando.toml` sets what it holds, so code that uses `ORIGIN` against a configuration without `[site].origin` fails to compile. `examples/axum` is a whole site.

Derivation runs only in the build script, and the display names it uses are ICU4X's unstable `icu_locale::names`, so sandō pins ICU4X exactly. A change there costs sandō a fix, never a running site a change.

## Upgrading

askamastar, askama_datastar, koan-kit-web, sando and `sdo` are released separately and used together, and a move to a new release of them is nearly always a change of versions alone. `sdo upgrade` makes that change in the whole git repository it is started in, whether or not there is a `Sando.toml`:

- **Each goes to its latest release, breaking ones included,** in every `Cargo.lock`. A requirement in a `Cargo.toml` is changed only where it does not admit that release, with as many numbers as it had: `"0.22"` becomes `"0.31"`. One with an operator, such as `=0.22.0`, is not changed. Nothing else in a lockfile moves but what the new releases need.
- **The full version of `sdo` that a mise.toml pins goes with them,** both the tool and the `?ref=v…` of the [tasks](#as-mise-tasks).
- **A dependency on a path or on git is left alone,** and so are `latest` and `?ref=main`.
- **The router is written again** where `sdo` wrote one, and each package that names one of these crates is checked with `cargo check --all-targets`, with its default features.
- **A repository with a `changelog.d/` gets a fragment** with the versions, such as `changelog.d/unreleased/internal/askamastar-0.9.0.md`. What the move means to those who use the application is for a person to add.

If a lockfile cannot have the latest of each and no other version, the command fails and changes nothing, and names the crate that needs the older one. Two versions of askama_datastar do not work together: markup from one is not markup to the other. If the result does not compile, the command fails and leaves the change to be finished. It does not start with changes to tracked files that are not committed, so running it again does not pass off such a result as done.

It says what moved, from which version to which, and where the releases describe what they change. That is worth reading when it compiles, too: a release of koan-kit-web can change how a page looks, which no check here notices.

It is for the latest `sdo` to make, since that writes the router: an older one refuses, and gives the command that runs the latest.

With nothing to upgrade it succeeds and changes nothing, so a scheduled job can run it. `sdo upgrade --check` only lists what is behind, and exits with 0 when nothing is, 3 when something is, and 1 when it could not tell. It compiles nothing, so an upgrade that was left unfinished is not behind either.

A file that is generated from a crate and committed, such as a stylesheet that includes koan-kit-web's, is not generated again. Neither is a package checked for `wasm32`.

## Other languages

`sdo` asks nothing of an app beyond [the contract](#the-contract), so the app can be written in any language. `examples/` has one site five ways, the three that `sdo new` starts from, and a website over a GraphQL API. CI builds every one with `sdo build`:

| Example | Stack | Under `sdo dev` |
|---|---|---|
| `axum` | Rust: axum, askama and this library | cargo rebuilds what changed; a literal template edit shows first |
| `datastar` | Rust: axum, askama, askama-datastar and askama-gettext | as `axum`, and a template edit is extracted into the catalogues, which the restarted app loads |
| `static` | Rust: axum, askama, askama-gettext and Tailwind, a site to prerender | as `datastar`, and Tailwind rebuilds the stylesheet as a template uses a new class |
| `askamastar` | Rust: axum and askamastar, a list whose open pages keep themselves up to date | as `axum`, and each open page's stream goes on from the rebuilt app |
| `minimal` | Rust: axum and askama, one page in one language | as `axum` |
| `graphql` | Rust: axum, askamastar and cynic, a website whose content comes from a GraphQL API | as `axum`, with a pretend API running beside it |
| `go` | Go's standard library: `net/http` and `html/template` | `go build` and a restart; a literal template edit shows first |
| `flask` | Python: Flask, Jinja and gunicorn, installed by uv | a restart; a literal template edit shows first |
| `hono` | TypeScript: Hono on Node, which runs the TypeScript as it is | a restart; the page is written in code, so nothing shows before it |

`[app].command` runs the server through `sh`, from the directory `Sando.toml` is in, and `[app].build`, when set, runs before it. What the library does for a Rust app, an app in another language does for itself, in a few dozen lines that each example has:

- **It binds `SANDO_ADDR`**, a `host:port` whose IPv6 host is in brackets.
- **It links an asset by its published name.** `sando-manifest.json` in `SANDO_ASSETS` is a JSON object from each source name to the name it was published under, so `style.css` is linked as `/` and its published name, `/style.1a2b3c4d.css`.
- **It serves each published name from `SANDO_ASSETS`.** A published name that differs from its source name carries a hash and is served with `public, max-age=31536000, immutable`; one that does not is fixed, and is served for an hour. Anything else, the manifest included, is not found.
- **It reads the manifest again when the file changes.** `sdo dev` publishes a changed stylesheet under its new name without restarting the app, so an app that keeps the first manifest goes on linking the old stylesheet.
- **It answers `[app].ready`** once it can take traffic, and stops on SIGINT and SIGTERM.

Under `sdo dev` there is no cargo to say whether a change compiled anything, so every change under the directory `Sando.toml` is in runs `[app].build` and restarts the app, beside the running one as always. The exceptions are what git ignores, the assets, which are republished, and what a step claims with `on`. The literal template preview works as it does with askama for templates in `templates/` that use its delimiters, `{{ }}`, `{% %}` and `{# #}`, as Jinja and Go's `html/template` do: both copy a template's literal text into the page unchanged, which is what makes patching it in safe.

`sando::build::configure()` and the constants it generates are Rust's alone. An app in another language reads what it needs from `Sando.toml` itself, and derives no locale names.

## Installing

```sh
mise use github:radiosilence/sando   # a release's binary
cargo binstall sando-cli            # the same, through cargo
cargo install sando-cli             # built from source
```

### As mise tasks

`tasks/` holds `dev`, `serve` and `build` as [mise](https://mise.jdx.dev) tasks, so `mise run dev` starts a site on sandō as it does any other repository. A site includes the directory from git and lists `sdo` among its own tools, since an include brings tasks alone:

```toml
[tools]
"github:radiosilence/sando" = "latest"

[settings]
experimental = true              # including tasks from git is experimental in mise

[task_config]
includes = ["git::https://github.com/radiosilence/sando.git//tasks?ref=main", "mise-tasks"]
```

A later include wins, so a site's own task of the same name replaces the shared one. What a site needs done before its assets build belongs in a step in `Sando.toml`, which all three commands run.

The binary is `sdo`, since `sd` is a popular sed replacement and the `sdo` crate is an unrelated library.

Shell completions are generated by the binary, so they always match the installed version:

```sh
sdo completions zsh > ~/.zfunc/_sdo                                  # with ~/.zfunc on $fpath
sdo completions bash > ~/.local/share/bash-completion/completions/sdo
sdo completions fish > ~/.config/fish/completions/sdo.fish
```

## Layout

```
crates/sando/       the library: config (discovery, parsing, CLDR names), build (codegen),
                    listener, Assets, and the pipeline's hashing and rewriting
crates/sando-cli/   the sdo binary; tests/ runs its commands end to end, and templates/ is what
                    sdo new writes, most of it links into examples/
examples/axum/      a site on sandō, which the end-to-end tests build, serve and crawl
examples/datastar/  the site with Datastar patches and gettext catalogues
examples/askamastar/ an application on askamastar, examples/minimal/ one page on axum, and
                    examples/static/ a site to prerender: the templates of sdo new
examples/graphql/   a website over a GraphQL API, and in api/ the API it asks
examples/go/        the same site in Go, examples/flask/ in Python, examples/hono/ in
                    TypeScript; mise run examples builds each with sdo build
scripts/            changelog, versions, release and the examples' check
changelog.d/        changelog fragments (CHANGELOG.md is generated)
```

## Development

mise lists the tasks. `mise run check` runs what CI runs short of the audit and release builds; `mise run fast` runs the checks that take seconds; `mise run dev` runs the Rust example under `sdo dev`, and `mise run dev datastar`, `static`, `askamastar`, `minimal`, `graphql`, `go`, `flask` or `hono` another. `mise run examples` builds the examples but `axum` with `sdo build` and checks what the crawl wrote, installing each one's tools from its own `mise.toml`. `mise run new` makes a site for each template and deployment, and builds and checks it with its own tasks. `mise run browser` runs one on askamastar under `sdo dev`, opens it in Chrome and edits it, since only a browser shows whether the two leave each other's changes to the page alone.

## Releasing

`mise run release patch|minor|major` (or the `Release` workflow) opens a `release-vX.Y.Z` pull request that bumps every version and cuts the changelog. Merging it is the release: CI builds `sdo` for Linux (x86_64 and aarch64, static musl) and macOS (aarch64, signed and notarised), publishes `sando` and then `sando-cli` to crates.io through trusted publishing, and publishes the GitHub release with the archives attached. Tags are never pushed by hand. A version releases only once `CHANGELOG.md` has its `## <version>` section, which the release pull request writes: a push to main that changes the version without one fails, and a manual run without one releases nothing.

## Licence

MIT or Apache 2.0, at your option.
