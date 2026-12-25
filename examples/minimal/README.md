# A minimal site on sandō

One page on axum and askama, that greets whoever its form names. It is the site that `sdo new --template minimal` writes, to grow into whatever you like. The page is in `src/routes/index.rs`, and one at `/about` would be in `src/routes/about.rs`.

From this directory, with `sdo` built from the repository (`mise run dev minimal` from the root does the same):

```sh
sdo dev      # http://127.0.0.1:3000, brought up to date as files change
sdo build    # one binary, dist/minimal-example, with its assets inside
```

`sdo-new:` marks the lines that only some sites get, by how they are deployed and drawn.
