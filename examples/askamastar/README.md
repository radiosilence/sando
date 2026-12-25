# sandō with askamastar

A shopping list shared by everyone who has it open, on [askamastar](https://askamastar.radiosilence.dev): an address is a struct, a page is an address with what it loads and the template that draws it, and a page that is open is sent what changes. What one window adds or ticks shows in every other, whether the list shows everything or only what is left is in the address, and all of it works with scripts turned off.

## Running it

From this directory, with `sdo` built from the repository (`mise run dev askamastar` from the root does the same):

```sh
sdo dev      # http://127.0.0.1:3000, brought up to date as files change
sdo serve    # the release build
```

`sdo build` makes it one binary, `dist/askamastar-example`, with its assets inside.

The list is in memory (`src/items.rs`), so it begins again whenever the app does, a rebuild under `sdo dev` included.

This is the site that `sdo new --template askamastar` writes. The library is the site, given its state, and `src/main.rs` makes the state and serves it, so that keeping the list elsewhere, or running somewhere that has no socket to listen on, changes one file. Its pages are in `src/routes/`, each in the file that is [named for its address](https://docs.rs/askamastar/latest/askamastar/reference/index.html#files).

## Under sdo dev

Two things change an open page in place: askamastar, with what the app has changed, and `sdo dev`, with what the source has. They work together as follows, which `mise run browser` checks in Chrome:

- **The streams of open pages pass through the proxy as they are.** When a rebuilt app takes over, each page's stream ends with the old one and connects to the new one by itself.
- **`open_until` in `src/main.rs` ends those streams when the app is asked to stop.** Without it the replaced app would wait for as long as a page is open, until `sdo` kills it.
- **What is typed survives a rebuild**, and so does an element under `askamastar::keep`, which `sdo dev` leaves alone as askamastar does. An edit to the template inside such an element shows once the page is loaded again.
- **Assets are sandō's and Datastar is askamastar's.** `Assets::href` names the stylesheet, `askamastar::head()` the script, and `.datastar()` serves it.
