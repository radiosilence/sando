# sandō

The library half of [sando](https://github.com/radiosilence/sando), a toolchain for server-rendered askama sites. It is optional: `sdo` works with any server that reads `SANDO_ADDR` and `SANDO_ASSETS`.

- `sando::build::configure()` (feature `build`), in `build.rs`, reads `Sando.toml`, checks the catalogues against the locales, derives each locale's names and direction from CLDR, and writes the values as constants.
- `sando::include_config!()` brings those constants into the app: `ORIGIN`, `SOURCE`, `LOCALES`, `FUZZY` and `ENTRIES`, each present only when `Sando.toml` sets it, and `EMBEDDED`, the assets of a program that carries them.
- `sando::listener()` (feature `listener`, on by default) binds `SANDO_ADDR`, or takes a socket passed in `LISTEN_FDS`.
- `sando::Assets` (feature `assets`) has the assets `sdo` published, from their directory or from the program itself: `href("style.css")` gives a template the hashed URL, and `service()` serves them with year-long caching for hashed names and an hour for fixed ones.
- `sando::config` (feature `config`) is the parser `sdo` uses, and `sando::pipeline` (feature `pipeline`) its hashing and reference rewriting.

See the repository's README for `Sando.toml` and an example.

Licensed under MIT or Apache 2.0, at your option.
