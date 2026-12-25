# A website over a GraphQL API

A bookshop's website: what has come in, a page for each book and each author, a search, and where the shop is. The books and the authors are not in it. They are in an API, which it asks in GraphQL for what a page shows, as a site asks a CMS, a shop or a listings service.

From this directory, with `sdo` built from the repository (`mise run dev graphql` from the root does the same):

```sh
sdo dev      # http://127.0.0.1:3000, and the API at 127.0.0.1:4000
sdo build    # one binary, dist/graphql-example, with the API running
```

| | |
|---|---|
| `src/routes/` | The pages, each in the file [named for its address](https://docs.rs/askamastar/latest/askamastar/reference/index.html#files). What a page asks for is a struct beside its view. |
| `src/routes/__root.rs` | What every page has around it, how a page asks, and what is shown in place of one: a 404 for a book that is not there, and a 503 while the API does not answer. |
| `src/api.rs` | The request itself. |
| `schema.graphql` | The API's schema. [cynic](https://cynic-rs.dev) makes a query of each struct and checks it against this as the site compiles. |
| `api/` | The pretend API, a program of its own, which `sdo dev` runs as a step. |

A book in a list is one struct, `Listed`, that is both the query and the view. A page that lists books has it in its own query, so what the list shows is asked for wherever the list is.

`sdo build` draws the pages of the books and the authors, which are the same for everyone, and builds them into the binary. They are then served without asking the API, and only the search asks it. So the API has to be running for a build (`cargo run --package graphql-example-api`), and what changes in it shows on those pages after the next one.

`sdo dev` starts the pretend API once. A change in `api/` shows when `sdo dev` is started again.

## Over another API

`API_URL` is where the API is. Replace `schema.graphql` with its schema, which `cynic introspect` downloads, and take the `api` step out of `Sando.toml`. An API at `https://` takes reqwest's `rustls` feature.
