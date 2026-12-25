# static-example

A static site: pages of [askamastar](https://askamastar.radiosilence.dev), written out as files by [sandō](https://github.com/radiosilence/sando). It sends the browser no script.

```sh
mise install     # Rust, sdo, Tailwind and the template formatter
mise run dev     # http://127.0.0.1:3000, with every change shown in the open pages
mise run check   # formatting, lints, templates and tests
mise run build   # the site, in dist/
```

| | |
|---|---|
| `src/routes/__root.rs` | What every page has around it, and what a page is loaded from |
| `src/routes/index.rs`, `about.rs`, `404.rs` | A page each, at `/`, at `/about`, and for an address that is not there |
| `src/routes.rs` | The router, which `sdo` writes from those files |
| `src/lib.rs` | The same pages at the path of each language, and the headers every response carries |
| `templates/` | What they are drawn with, in the first language of `Sando.toml`, in folders named as in `src/routes/` |
| `styles/app.css` | The stylesheet, for Tailwind |
| `assets/` | Files published under a hashed name, which `layout.asset("mark.svg")` gives |
| `locales/` | The translations, as gettext catalogues |
| `Sando.toml` | The site's address, languages and build steps. Set `origin` to where it is served |

## Adding a page

A file in `src/routes/` is named for the address of its page, in [TanStack Router's names](https://docs.rs/askamastar/latest/askamastar/reference/index.html#files): `about.rs` is `/about`, and `posts/$slug.rs` is `/posts/{slug}`. Make an empty one while `mise run dev` runs, and `sdo` fills it in with a page and a template to start from. It writes the router whenever a file there is added, moved or removed. `sdo routes` does so without a server running, and lists every address with the file that it is in.

What a page of the site links to, `mise run build` writes; list any other under `entries` in `Sando.toml`. The links at the top of every page are in `templates/__root/nav.html`.

A site that comes to need a server keeps these pages as they are: `sdo new --template askamastar` shows one whose pages change while they are open.

## Languages

Text goes in a template as `{{ __("Hello") }}`, and `mise run dev` writes it into every catalogue as it is saved. `mise run messages` does so by hand. What a language has not translated is shown as the template has it.

To add a language, list it in `Sando.toml`, make an empty `locales/<code>/messages.po`, and run `mise run messages`.
<!-- sdo-new: koan -->

## The kōan web kit

The controls, the colours and the type are [koan-kit-web](https://crates.io/crates/koan-kit-web)'s. A control is a value written in a template, `{{ koan_kit_web::Button::primary("add").submit() }}`, and the site's own colour goes in `styles/app.css`. `mise run kit` links the crate's source to `styles/kit`, which the stylesheet is compiled from, so moving the version in `Cargo.toml` moves both. `mise run check` refuses classes that are not in the kit's look.
<!-- sdo-new: end -->

## Deploying

<!-- sdo-new: files -->
`dist/` is the whole site, for any host of static files. `404.html` is the page for an address that is not there. `_headers` has Cloudflare and Netlify answer with the headers in `src/lib.rs`; another host needs them set in its own way.
<!-- sdo-new: end -->
<!-- sdo-new: container -->
`mise run image` builds the site and an image of it on [nano-web](https://github.com/radiosilence/nano-web), which serves it on port 3000:

```sh
docker run --rm -p 3000:3000 static-example
```

To run it elsewhere, build the image under its name in a registry and push it. `ARCH` is the processor it will run on, `x86_64` or `aarch64`, and this machine's unless it is given.

```sh
IMAGE=ghcr.io/you/static-example:1 ARCH=x86_64 mise run image
docker push ghcr.io/you/static-example:1
```

On Kubernetes, set `image` and `host` in `kubernetes.yaml` and run `kubectl apply --filename kubernetes.yaml`. A private image, as one pushed to ghcr.io is at first, needs a [pull secret](https://kubernetes.io/docs/tasks/configure-pod-container/pull-image-private-registry/). The site is behind an Ingress of the cluster's default class, and no request is dropped while a new version takes over. It needs Kubernetes 1.30. The Ingress has no `tls`, since where certificates come from is the cluster's to say.

nano-web answers with headers of its own, not those in `src/lib.rs`, so a Content-Security-Policy is for whatever stands in front of it to add. It says `Not Found` for an address that is not there, without the page in `404.html`.
<!-- sdo-new: end -->
<!-- sdo-new: workers -->
`mise run preview` builds the site and runs it on this machine as Cloudflare would, on the port it prints. `mise run deploy` uploads it, as `wrangler.toml` says, once `mise exec -- wrangler login` has signed in to an account. It prints the address, `https://static-example.<your subdomain>.workers.dev`. For a domain that is on Cloudflare, add it to `wrangler.toml`:

```toml
[[routes]]
pattern = "www.example.com"
custom_domain = true
```

Cloudflare serves `404.html` for an address that is not there, and answers with the headers in `src/lib.rs`, which `sdo build` writes into `_headers`.
<!-- sdo-new: end -->
