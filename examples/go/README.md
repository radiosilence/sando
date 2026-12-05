# sando with Go

The example site in Go, on the standard library alone: `html/template` renders the page, and `net/http` serves it with the published assets.

## Running it

[mise](https://mise.jdx.dev) installs the Go that `mise.toml` names; `sdo` comes from a release ([Installing](../../README.md#installing)).

```sh
mise install
sdo dev      # http://127.0.0.1:3000, brought up to date as files change
sdo build    # the site, crawled into dist/
```

`Sando.toml` builds the binary with `go build` and runs it. Under `sdo dev` every change builds and restarts it, in under a second once Go's build cache is warm. An edit to the literal text of `templates/index.html` shows in the open page within about a tenth of a second, before the restart: Go's templates copy literal text into the page unchanged, as askama does, so `sdo` patches it into the page the running app renders.

## What it does for sdo

`main.go` keeps [the contract](../../README.md#other-languages):

- It listens on `SANDO_ADDR`.
- `assets` reads `sando-manifest.json` from `SANDO_ASSETS`. Templates link an asset by its published name with `{{ asset "style.css" }}`, and `assets` serves each published name with its cache lifetime. It reads the manifest again when the file changes, so a stylesheet `sdo dev` republishes reaches the page without a restart.
- It stops on SIGINT and SIGTERM.

The templates are embedded with `//go:embed`, so the binary and the published assets are the whole site.
