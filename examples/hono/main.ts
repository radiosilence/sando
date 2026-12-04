// A site on sando in TypeScript: a Hono app on Node whose page links its
// stylesheet by the name sdo published it under, and which serves the
// published assets itself. Node runs this file as it is, so there is no
// build step.

import { readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import { serve } from "@hono/node-server";
import { Hono } from "hono";
import { html } from "hono/html";
import { getMimeType } from "hono/utils/mime";
import { z } from "zod";

const IMMUTABLE = "public, max-age=31536000, immutable";
const HOUR = "public, max-age=3600";

const Env = z.object({ SANDO_ADDR: z.string(), SANDO_ASSETS: z.string() });
/** Each source name and the name it was published under. */
const Manifest = z.record(z.string(), z.string());

/**
 * The files sdo published into `SANDO_ASSETS`, with the manifest naming
 * each: `style.css` as `style.1a2b3c4d.css`. The manifest is read again when
 * it changes on disk, since `sdo dev` publishes a changed stylesheet under
 * its new name without restarting the app.
 */
class Assets {
  readonly dir: string;
  #manifest: string;
  #stamp = "";
  #names: Record<string, string> = {};
  #hashed = new Map<string, boolean>();

  constructor(dir: string) {
    this.dir = dir;
    this.#manifest = join(dir, "sando-manifest.json");
    this.#refresh();
  }

  /** The URL of the asset published for `name`, for the page. */
  href(name: string) {
    this.#refresh();
    const published = this.#names[name];
    if (published === undefined) throw new Error(`no asset ${name}`);
    return `/${published}`;
  }

  /** Whether `path` is a published name, and if so whether it carries a hash. */
  hashed(path: string) {
    this.#refresh();
    return this.#hashed.get(path);
  }

  #refresh() {
    const { mtimeMs, size } = statSync(this.#manifest);
    const stamp = `${mtimeMs}:${size}`;
    if (stamp === this.#stamp) return;
    this.#names = Manifest.parse(JSON.parse(readFileSync(this.#manifest, "utf8")));
    this.#hashed = new Map(
      Object.entries(this.#names).map(([source, published]) => [published, published !== source]),
    );
    this.#stamp = stamp;
  }
}

const env = Env.parse(process.env);
const assets = new Assets(env.SANDO_ASSETS);

const page = (stack: string[]) => html`<!doctype html>
<html lang="en">
  <head>
    <meta charset="utf-8">
    <meta name="viewport" content="width=device-width, initial-scale=1">
    <title>sando with Hono</title>
    <link rel="stylesheet" href="${assets.href("style.css")}">
  </head>
  <body>
    <h1>sando with Hono</h1>
    <p>A page rendered by Hono on Node and served through sdo.</p>
    <ul>
      ${stack.map((item) => html`<li>${item}</li>`)}
    </ul>
  </body>
</html>`;

const app = new Hono();
app.get("/healthz", (c) => c.text("ok"));
app.get("/", (c) => c.html(page(["Hono", "Node", "TypeScript"])));
// Each published name, a hashed one to be cached for a year and a fixed one
// for an hour; anything else is not found.
app.get("/*", (c) => {
  const name = decodeURIComponent(c.req.path.slice(1));
  const hashed = assets.hashed(name);
  if (hashed === undefined) return c.notFound();
  return c.body(new Uint8Array(readFileSync(join(assets.dir, name))), 200, {
    "Content-Type": getMimeType(name) ?? "application/octet-stream",
    "Cache-Control": hashed ? IMMUTABLE : HOUR,
  });
});

// SANDO_ADDR is `host:port`, with an IPv6 host in brackets.
const colon = env.SANDO_ADDR.lastIndexOf(":");
const server = serve({
  fetch: app.fetch,
  hostname: env.SANDO_ADDR.slice(0, colon).replace(/^\[(.*)\]$/, "$1"),
  port: Number(env.SANDO_ADDR.slice(colon + 1)),
});
const stop = () => server.close(() => process.exit(0));
process.on("SIGINT", stop);
process.on("SIGTERM", stop);
