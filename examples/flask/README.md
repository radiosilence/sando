# sandō with Flask

The example site in Python: Flask routes requests, Jinja renders the page, and gunicorn serves it. [uv](https://docs.astral.sh/uv/) installs the dependencies from `uv.lock` when the app first starts, and uses a Python of 3.12 or later, downloading one if there is none.

## Running it

[mise](https://mise.jdx.dev) installs the uv that `mise.toml` names; `sdo` comes from a release ([Installing](../../README.md#installing)).

```sh
mise install
sdo dev      # http://127.0.0.1:3000, brought up to date as files change
sdo build    # the site, crawled into dist/
```

Under `sdo dev` every change restarts gunicorn, which takes about 0.15 s. An edit to the literal text of `templates/index.html` shows in the open page sooner, within about a tenth of a second: Jinja shares askama's delimiters and copies literal text into the page unchanged, so `sdo` patches it into the page the running app renders.

## What it does for sdo

`app.py` keeps [the contract](../../README.md#other-languages):

- gunicorn listens on `SANDO_ADDR` (`--bind` in `Sando.toml`) and stops on SIGINT and SIGTERM. `--no-control-socket` lets two run at once, as they do while `sdo dev` swaps one for the next.
- `Assets` reads `sando-manifest.json` from `SANDO_ASSETS`. Templates link an asset by its published name with `{{ asset('style.css') }}`, and `published` serves each published name with its cache lifetime. The manifest is read again when the file changes, so a stylesheet `sdo dev` republishes reaches the page without a restart.
