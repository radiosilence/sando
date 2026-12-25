# A static site on sandō

A site to prerender: pages of [askamastar](https://askamastar.radiosilence.dev) in three languages through [askama_gettext](https://github.com/radiosilence/askama-gettext), a stylesheet from Tailwind, a page for addresses that are not there, and the headers a static host should answer with. It is the site that `sdo new --template static` writes.

Its pages are what an application's are, in files [named for their addresses](https://docs.rs/askamastar/latest/askamastar/reference/index.html#files) as in `examples/askamastar`. None of them asks for askamastar's script, so what is written is HTML and a stylesheet.

From this directory, with `sdo` built from the repository (`mise run dev static` from the root does the same):

```sh
mise install   # Tailwind
sdo dev        # http://127.0.0.1:3000, brought up to date as files change
sdo build      # the site, in dist/
```

Under `sdo dev`, the `tailwind` step rebuilds the stylesheet when a template uses a new class, and the `messages` step writes the templates' messages into the catalogues in `locales/`.

`sdo-new:` marks the lines that only some sites get, by how they are deployed.
