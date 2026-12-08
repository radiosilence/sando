# sandō with Datastar and gettext

The example site on the stack sandō was written for: axum serves it, askama renders it, [askama-datastar](https://github.com/radiosilence/askama-datastar) sends the same templates back as Datastar patches over server-sent events, and [askama-gettext](https://github.com/radiosilence/askama-gettext) translates them from gettext catalogues.

## Running it

From this directory, with `sdo` built from the repository (`mise run dev datastar` from the root does the same):

```sh
sdo dev      # http://127.0.0.1:3000, brought up to date as files change
sdo build    # the site, crawled into dist/
```

The button posts to the server, which answers with `templates/count.html` as a patch; typing a name asks it for `templates/greeting.html`. Each locale has its own routes, so a patch is rendered in the language of the page that asked for it. The crawl writes each locale's page as the app first renders it; the patches need the running app.

## Under sdo dev

The proxy injects its client into whole documents only, and passes Datastar's event streams through unbuffered, so a patch reaches the page as the app sends it. When a change rebuilds the app, the page is morphed into the new render, keeping the name typed into the field, since Datastar binds it.

The `messages` step in `Sando.toml` runs `src/bin/extract.rs` whenever a template changes. It reads every `__("…")` in `templates/` with askama's own parser and merges them into each catalogue under `locales/`: a new message arrives untranslated, a reworded one keeps its old translation flagged fuzzy, which the site does not serve, and one no template uses is removed. cargo compiles nothing for a changed catalogue, so `sdo` restarts the app, which loads it; a translation edited by hand reaches the page the same way.

Extraction runs only under `sdo dev`, since a build that ran it would be rewriting its own input. `cargo run -p datastar-example --bin extract` runs it by hand.
