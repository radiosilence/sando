# minimal-example

One page on [axum](https://github.com/tokio-rs/axum) and [askama](https://askama.rs), developed and built with [sandō](https://github.com/radiosilence/sando).

```sh
mise install     # the tools
mise run dev     # http://127.0.0.1:3000, with every change shown in the open pages
mise run check   # formatting, lints, templates and tests
```

| | |
|---|---|
| `src/routes.rs` | Where everything is: which files `src/routes/` has |
| `src/routes/index.rs` | The page at `/`. A file there is named for the address of its page, so `items/id.rs` is for `/items/{id}` |
| `src/lib.rs` | The site around its pages, and the headers its responses carry |
<!-- sdo-new: binary container -->
| `src/main.rs` | The server, and how it stops |
<!-- sdo-new: end -->
<!-- sdo-new: workers -->
| `src/main.rs` | The site as a server, for `mise run dev` |
<!-- sdo-new: end -->
| `templates/`, `assets/` | What the pages are drawn with, the templates in folders named as in `src/routes/`. An asset is named with `Assets::href`, which gives its published address |
<!-- sdo-new: koan -->
| `styles/app.css` | The stylesheet, for Tailwind, over the kōan web kit's |
<!-- sdo-new: end -->
| `Sando.toml` | The site's address and how it is built. Set `origin` to where it is served |
<!-- sdo-new: koan -->

## The kōan web kit

The controls, the colours and the type are [koan-kit-web](https://crates.io/crates/koan-kit-web)'s. A control is a value written in a template, `{{ koan_kit_web::Button::primary("add").submit() }}`, and the site's own colour goes in `styles/app.css`. `mise run kit` links the crate's source to `styles/kit`, which the stylesheet is compiled from, so moving the version in `Cargo.toml` moves both. `mise run check` refuses classes that are not in the kit's look.
<!-- sdo-new: end -->

## Deploying

<!-- sdo-new: binary -->
`mise run build` writes `dist/minimal-example`: the server as one file, with its assets inside.

```sh
SANDO_ADDR=0.0.0.0:3000 dist/minimal-example
```

It is built for the machine it is built on. `CARGO_BUILD_TARGET=x86_64-unknown-linux-musl mise run build` makes one that runs on any x86-64 Linux, given that target and a linker for it.
<!-- sdo-new: end -->
<!-- sdo-new: container -->
`mise run up` builds the server for Linux, puts it in an image of its own (`Dockerfile`) and runs `compose.yaml` on <http://127.0.0.1:3000>, or on the port that `PORT` names. It needs Docker or OrbStack.

To run it elsewhere, build the image under its name in a registry and push it. `ARCH` is the processor it will run on, `x86_64` or `aarch64`, and this machine's unless it is given.

```sh
IMAGE=ghcr.io/you/minimal-example:1 ARCH=x86_64 mise run image
docker push ghcr.io/you/minimal-example:1
```

With Docker, copy `compose.yaml` there and run `IMAGE=ghcr.io/you/minimal-example:1 docker compose up --detach`.

On Kubernetes, set `image` and `host` in `kubernetes.yaml` and run `kubectl apply --filename kubernetes.yaml`. A private image, as one pushed to ghcr.io is at first, needs a [pull secret](https://kubernetes.io/docs/tasks/configure-pod-container/pull-image-private-registry/). It runs what `compose.yaml` does, behind an Ingress of the cluster's default class, and no request is dropped while a new version takes over. It needs Kubernetes 1.30. The Ingress has no `tls`, since where certificates come from is the cluster's to say.
<!-- sdo-new: end -->
<!-- sdo-new: workers -->
`mise run preview` builds the site and runs it on this machine as Cloudflare would, on the port it prints. `mise run deploy` uploads it, as `wrangler.toml` says, once `mise exec -- wrangler login` has signed in to an account. It prints the address, `https://minimal-example.<your subdomain>.workers.dev`. For a domain that is on Cloudflare, add it to `wrangler.toml`:

```toml
[[routes]]
pattern = "www.example.com"
custom_domain = true
```

Cloudflare serves the assets without asking the Worker, with the headers in `dist/_headers`, to which an `assets/_headers` adds. It runs as many of the Worker as there are requests for, so nothing it keeps in memory is there for the next one. `sdo new --template askamastar` writes a site that keeps something.
<!-- sdo-new: end -->
