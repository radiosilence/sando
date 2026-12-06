# sandō with Hono

The example site in TypeScript: [Hono](https://hono.dev) on Node, with the page written in Hono's `html` template literal. Node strips the types from `main.ts` and runs it as it is, so nothing is compiled.

## Running it

[mise](https://mise.jdx.dev) installs the Node and [aube](https://github.com/aubepkg/aube) that `mise.toml` names; `sdo` comes from a release ([Installing](../../README.md#installing)).

```sh
mise install
sdo dev      # http://127.0.0.1:3000, brought up to date as files change
sdo build    # the site, crawled into dist/
```

`Sando.toml` runs `aube install --frozen-lockfile` before each start, which takes a few hundredths of a second once the dependencies are in place, so a fresh checkout needs no separate install. Under `sdo dev` every change restarts the app, and an edit reaches the open page in about 0.3 s. The page is written in code rather than in a template file, so no part of an edit can show before the restart.

`aube exec tsc` checks the types.

## What it does for sdo

`main.ts` keeps [the contract](../../README.md#other-languages):

- It listens on `SANDO_ADDR`, taking an IPv6 host out of its brackets.
- `Assets` reads `sando-manifest.json` from `SANDO_ASSETS`, checking its shape with zod. The page links an asset by its published name with `assets.href("style.css")`, and the `/*` route serves each published name with its cache lifetime. The manifest is read again when the file changes, so a stylesheet `sdo dev` republishes reaches the page without a restart.
- It stops on SIGINT and SIGTERM.
