# askamastar-example

A site on [askamastar](https://askamastar.radiosilence.dev), developed and built with [sandō](https://github.com/radiosilence/sando).

```sh
mise install     # Rust, sdo and the template formatter
mise run dev     # http://127.0.0.1:3000, with every change shown in the open pages
mise run check   # formatting, lints, templates and tests
```

| | |
|---|---|
| `src/list.rs` | The page: its address, what it loads, and what its forms do |
| `src/items.rs` | Where the list is kept, and who is told when it changes. In memory, so it begins again when the app does |
| `src/lib.rs` | The router, and the headers every response carries |
| `src/main.rs` | The server: its limits, and how it stops |
| `templates/`, `assets/` | What the page is drawn with. An asset is named with `Assets::href`, which gives its published address |
| `Sando.toml` | The site's address and how it is built. Set `origin` to where it is served |

## Deploying

`mise run build` writes `dist/askamastar-example`: the server as one file, with its assets inside.

```sh
SANDO_ADDR=0.0.0.0:3000 dist/askamastar-example
```

It is built for the machine it is built on. `CARGO_BUILD_TARGET=x86_64-unknown-linux-musl mise run build` makes one that runs on any x86-64 Linux, given that target and a linker for it.

The list is in one process's memory, so run one. To run several, keep it in a store they share, and tell the others of a change.
