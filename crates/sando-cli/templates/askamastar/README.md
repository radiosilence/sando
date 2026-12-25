# askamastar-example

A site on [askamastar](https://askamastar.radiosilence.dev), developed and built with [sandō](https://github.com/radiosilence/sando).

```sh
mise install     # the tools
mise run dev     # http://127.0.0.1:3000, with every change shown in the open pages
mise run check   # formatting, lints, templates and tests
```

| | |
|---|---|
| `src/routes/__root.rs` | What every page has around it, and what a page is loaded from |
| `src/routes/index.rs` | The page at `/`: its address, and what it loads |
| `src/routes/index/-actions.rs` | What its forms do |
| `src/routes.rs` | The router, which `sdo` writes from those files |
<!-- sdo-new: memory -->
| `src/items.rs` | Where the list is kept, and who is told when it changes. In memory, so it begins again when the app does |
<!-- sdo-new: end -->
<!-- sdo-new: redis -->
| `src/items.rs` | Where the list is kept, and who is told when it changes: a Redis or a Valkey, at `REDIS_URL` |
<!-- sdo-new: end -->
<!-- sdo-new: workers -->
| `src/items/durable.rs` | Where the list is kept, and who is told when it changes: the SQLite of a Durable Object |
| `src/items.rs` | The same in memory, for `mise run dev` and the tests |
| `src/worker.rs` | The site on Cloudflare: all of it in one Durable Object |
<!-- sdo-new: end -->
| `src/lib.rs` | The site around its pages, and the headers its responses carry |
<!-- sdo-new: binary container -->
| `src/main.rs` | The server: its limits, and how it stops |
<!-- sdo-new: end -->
<!-- sdo-new: workers -->
| `src/main.rs` | The site as a server, for `mise run dev` |
<!-- sdo-new: end -->
| `templates/`, `assets/` | What the pages are drawn with, the templates in folders named as in `src/routes/`. An asset is named with `Assets::href`, which gives its published address |
<!-- sdo-new: koan -->
| `styles/app.css` | The stylesheet, for Tailwind, over the kōan web kit's |
<!-- sdo-new: end -->
| `Sando.toml` | The site's address and how it is built. Set `origin` to where it is served |

## Adding a page

A file in `src/routes/` is named for the address of its page, in [TanStack Router's names](https://docs.rs/askamastar/latest/askamastar/reference/index.html#files): `about.rs` is `/about`, and `items/$id.rs` is `/items/{id}`. Make an empty one while `mise run dev` runs, and `sdo` fills it in with a page and a template to start from. It writes the router whenever a file there is added, moved or removed.

A file whose name begins with `-` is in no address. It holds more of the page that it is beside, as `index/-actions.rs` does. In a page and in the files beside it `super` is that page's module, and anything else is named from `crate::routes`.

`sdo routes` writes the router without a server running, and lists every address with the file that it is in.
<!-- sdo-new: koan -->

## The kōan web kit

The controls, the colours and the type are [koan-kit-web](https://crates.io/crates/koan-kit-web)'s. A control is a value written in a template, `{{ koan_kit_web::Button::primary("add").submit() }}`, and the site's own colour goes in `styles/app.css`. `mise run kit` links the crate's source to `styles/kit`, which the stylesheet is compiled from, so moving the version in `Cargo.toml` moves both. `mise run check` refuses classes that are not in the kit's look.
<!-- sdo-new: end -->

## Deploying

<!-- sdo-new: binary -->
`mise run build` writes `dist/askamastar-example`: the server as one file, with its assets inside.

```sh
SANDO_ADDR=0.0.0.0:3000 dist/askamastar-example
```

It is built for the machine it is built on. `CARGO_BUILD_TARGET=x86_64-unknown-linux-musl mise run build` makes one that runs on any x86-64 Linux, given that target and a linker for it.

<!-- sdo-new: end -->
<!-- sdo-new: container -->
`mise run up` builds the server for Linux, puts it in an image of its own (`Dockerfile`) and runs `compose.yaml` on <http://127.0.0.1:3000>, or on the port that `PORT` names. It needs Docker or OrbStack.

To run it elsewhere, build the image under its name in a registry and push it. `ARCH` is the processor it will run on, `x86_64` or `aarch64`, and this machine's unless it is given.

```sh
IMAGE=ghcr.io/you/askamastar-example:1 ARCH=x86_64 mise run image
docker push ghcr.io/you/askamastar-example:1
```

With Docker, copy `compose.yaml` there and run `IMAGE=ghcr.io/you/askamastar-example:1 docker compose up --detach`.

On Kubernetes, set `image` and `host` in `kubernetes.yaml` and run `kubectl apply --filename kubernetes.yaml`. A private image, as one pushed to ghcr.io is at first, needs a [pull secret](https://kubernetes.io/docs/tasks/configure-pod-container/pull-image-private-registry/). It runs what `compose.yaml` does, behind an Ingress of the cluster's default class. It needs Kubernetes 1.30. The Ingress has no `tls`, since where certificates come from is the cluster's to say.

<!-- sdo-new: end -->
<!-- sdo-new: memory -->
The list is in one process's memory, so run one, and stop it before a new version starts. To run several, keep it in a store they share, and tell the others of a change: `sdo new --state redis` writes this site so.
<!-- sdo-new: end -->
<!-- sdo-new: redis -->
`REDIS_URL` names the Redis or Valkey that keeps the list, `redis://127.0.0.1/` unless it is set. Any number of processes can serve the site from one, and a change made in one shows in the pages that the others have open. Under `mise run dev`, `sdo` runs a Valkey that begins empty each time.
<!-- sdo-new: end -->
<!-- sdo-new: workers -->
`mise run preview` builds the site and runs it on this machine as Cloudflare would, on the port it prints. `mise run deploy` uploads it, as `wrangler.toml` says, once `mise exec -- wrangler login` has signed in to an account. It prints the address, `https://askamastar-example.<your subdomain>.workers.dev`. For a domain that is on Cloudflare, add it to `wrangler.toml`:

```toml
[[routes]]
pattern = "www.example.com"
custom_domain = true
```

The whole site runs in one Durable Object, so every request finds the same list and every open page is told of a change. The list is in the object's SQLite, and stays when the object is stopped. Cloudflare serves the assets without asking it, with the headers in `dist/_headers`, to which an `assets/_headers` adds.

One object is one thread in one place, which Cloudflare limits to about 1,000 requests a second, and it runs for as long as somebody has a page open. The free plan allows an amount of that each day, and refuses what is over it rather than charging ([limits](https://developers.cloudflare.com/durable-objects/platform/pricing/)).
<!-- sdo-new: end -->
