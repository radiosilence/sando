// sdo dev's client, injected into every HTML document the dev server
// proxies. It listens on /_sando/events and brings each change into the page
// in place: the page fetches its own URL again and morphs the result into the
// document, so scroll position, form state and Datastar's signals survive.

import { Idiomorph } from "/_sando/idiomorph.js";

const meta = (name) =>
  document.querySelector(`meta[name="${name}"]`)?.getAttribute("content");

// The generation of the site this page shows.
let shown = meta("sando-generation");
// sdo's own page, shown while no app runs, reloads rather than morphs.
const statusPage = meta("sando-page") != null;
// A document that is not HTML is shown in a frame, which reloads.
let frame = document.getElementById("sando-frame");

const overlay = createOverlay();

// What a person has changed in a form, which a fresh render cannot know.
const touched = new WeakSet();
for (const type of ["input", "change", "toggle"]) {
  document.addEventListener(type, (event) => touched.add(event.target), true);
}

function onStatus(status) {
  overlay.show(status);
  if (statusPage) {
    // Shown while no app answered: reload once one does.
    if (status.serving) setTimeout(() => location.reload(), status.generation === shown ? 1000 : 0);
    return;
  }
  if (status.generation !== shown) refresh(status.generation);
}

// One tab holds the event stream and passes what it hears to the others,
// since a browser allows six connections to a host over HTTP/1.1 and each
// stream holds one. When that tab closes, the lock passes to another.
const channel = new BroadcastChannel("sando");
let latest = null;
channel.addEventListener("message", ({ data }) => {
  if (data.status) onStatus(data.status);
  if (data.ask && latest) channel.postMessage({ status: latest });
});
function listen(share) {
  const events = new EventSource("/_sando/events");
  events.addEventListener("status", (event) => {
    latest = JSON.parse(event.data);
    if (share) channel.postMessage({ status: latest });
    onStatus(latest);
  });
}
// Locks exist only in a secure context, which loopback is and an address on
// the network is not; there each tab listens for itself.
if (navigator.locks) {
  navigator.locks.request("sando-events", () => {
    listen(true);
    // Held for as long as this tab lives.
    return new Promise(() => {});
  });
  // A tab that does not hold the stream asks for the state as it stands.
  channel.postMessage({ ask: true });
} else {
  listen(false);
}

let wanted = null;
let running = false;

// Brings the page to `generation`, once at a time: a change arriving while
// one is applied is applied after it.
async function refresh(generation) {
  wanted = generation;
  if (running) return;
  running = true;
  try {
    while (wanted !== shown) {
      const goal = wanted;
      await update();
      shown = goal;
    }
  } catch (error) {
    console.error("sdo: updating the page in place failed, so reloading it", error);
    location.reload();
  } finally {
    running = false;
  }
}

async function update() {
  if (statusPage) return reload();
  if (frame) return reframe();
  const response = await fetch(location.href, { cache: "no-store" });
  const type = response.headers.get("content-type") ?? "";
  if (response.redirected || !type.startsWith("text/html")) return reload();
  const next = new DOMParser().parseFromString(await response.text(), "text/html");
  // The app stopped between the notice and the fetch; its failure is shown.
  if (next.querySelector('meta[name="sando-page"]')) return;
  if (scripts(document) !== scripts(next)) return reload();
  await swapStylesheets(next);
  Idiomorph.morph(document.documentElement, next.documentElement, {
    head: {
      style: "merge",
      // Scripts are compared above; one added by another script stays.
      shouldRemove: (element) => element.localName !== "script",
    },
    callbacks: {
      beforeNodeRemoved: (node) => node !== overlay.host,
      beforeNodeMorphed: (old, fresh) =>
        !(ignoresMorph(old) && ignoresMorph(fresh)),
      beforeAttributeUpdated: (name, element) => !kept(name, element),
    },
  });
}

// A reload never returns: the page goes.
function reload() {
  location.reload();
  return new Promise(() => {});
}

// What the scripts that run on the page are. A script cannot be swapped into
// a running page, so a page whose scripts changed is reloaded.
function scripts(doc) {
  const runs = new Set(["", "module", "importmap", "text/javascript", "application/javascript"]);
  return [...doc.querySelectorAll("script")]
    .filter((script) => runs.has((script.getAttribute("type") ?? "").trim().toLowerCase()))
    .map((script) => script.getAttribute("src") ?? script.textContent)
    .join("\n");
}

// Loads each new stylesheet beside the one it replaces and removes the old
// once the new has loaded, so the page is never unstyled in between.
async function swapStylesheets(next) {
  const selector = 'link[rel~="stylesheet"]';
  const current = [...document.head.querySelectorAll(selector)];
  const wantedLinks = [...next.head.querySelectorAll(selector)];
  const have = new Set(current.map((link) => link.getAttribute("href")));
  const loads = [];
  wantedLinks.forEach((link, index) => {
    if (have.has(link.getAttribute("href"))) return;
    const fresh = document.importNode(link, true);
    loads.push(
      new Promise((resolve) => {
        fresh.addEventListener("load", resolve, { once: true });
        fresh.addEventListener("error", resolve, { once: true });
        setTimeout(resolve, 3000);
      }),
    );
    const beside = current[index];
    if (beside) beside.after(fresh);
    else document.head.append(fresh);
  });
  await Promise.all(loads);
  const keep = new Set(wantedLinks.map((link) => link.getAttribute("href")));
  for (const link of current) {
    if (!keep.has(link.getAttribute("href"))) link.remove();
  }
}

// Datastar's markers: an element both versions mark is left as it is.
function ignoresMorph(node) {
  return node instanceof Element && node.hasAttribute("data-ignore-morph");
}

// State a person has given the page, which a fresh render cannot know: what
// they typed, ticked, chose and opened; a value Datastar binds to a signal;
// and the attributes an element asks Datastar to keep. A field nobody has
// touched, a hidden one above all (a token, an id), takes the new render's
// value.
function kept(name, element) {
  const preserved = (element.getAttribute("data-preserve-attr") ?? "").split(/\s+/);
  if (preserved.includes(name)) return true;
  const control = element instanceof HTMLOptionElement ? element.closest("select") : element;
  const bound = control?.getAttributeNames().some((attribute) => attribute.startsWith("data-bind"));
  switch (name) {
    case "value":
    case "checked":
    case "selected":
      return (
        (element.type !== "hidden" && control !== null && touched.has(control)) || !!bound
      );
    case "open":
      return element instanceof HTMLDialogElement || touched.has(element);
    default:
      return false;
  }
}

// Reloads the frame showing a document that is not HTML, keeping the old
// one on screen until the new one has loaded.
async function reframe() {
  const fresh = frame.cloneNode();
  fresh.removeAttribute("id");
  fresh.classList.add("sando-loading");
  const loaded = new Promise((resolve) => {
    fresh.addEventListener("load", resolve, { once: true });
    setTimeout(resolve, 5000);
  });
  frame.after(fresh);
  await loaded;
  frame.remove();
  fresh.classList.remove("sando-loading");
  fresh.id = "sando-frame";
  frame = fresh;
}

// What sdo has to say over the page: a badge while a build runs, and the
// error while one stands. It lives in a shadow root, so the page's styles
// cannot reach it, and is styled by a constructed stylesheet, which a
// Content-Security-Policy's style-src does not govern.
function createOverlay() {
  const host = document.createElement("sando-overlay");
  const root = host.attachShadow({ mode: "open" });
  const sheet = new CSSStyleSheet();
  sheet.replaceSync(`
    :host { all: initial; }
    [hidden] { display: none !important; }
    .badge {
      position: fixed; right: 12px; bottom: 12px; z-index: 2147483647;
      padding: 4px 10px; border-radius: 999px;
      background: #1c1c1c; color: #e8e8e8; opacity: 0.9;
      font: 12px/1.4 ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
    }
    .backdrop {
      position: fixed; inset: 0; z-index: 2147483647; overflow: auto;
      padding: 6vh 4vw; background: rgba(0, 0, 0, 0.55);
    }
    .panel {
      position: relative; max-width: 72rem; margin: 0 auto;
      padding: 18px 22px; border-top: 4px solid #e5484d; border-radius: 6px;
      background: #181818; color: #e8e8e8;
      font: 13px/1.5 ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
    }
    .title { margin: 0 2rem 12px 0; font-weight: 600; white-space: pre-wrap; }
    pre { margin: 0; white-space: pre-wrap; overflow-wrap: anywhere; font: inherit; }
    button {
      position: absolute; top: 10px; right: 12px; border: 0; background: none;
      color: inherit; font: 20px/1 sans-serif; cursor: pointer;
    }
  `);
  root.adoptedStyleSheets = [sheet];

  const badge = make("div", "badge", "Building…");
  const backdrop = make("div", "backdrop");
  const panel = make("div", "panel");
  const title = make("p", "title");
  const detail = make("pre");
  const close = make("button", null, "×");
  close.setAttribute("aria-label", "Dismiss");
  panel.append(close, title, detail);
  backdrop.append(panel);
  root.append(badge, backdrop);

  let dismissed = null;
  close.addEventListener("click", () => {
    backdrop.hidden = true;
    dismissed = title.textContent + detail.textContent;
  });

  return {
    host,
    show({ building, failure }) {
      if (!host.isConnected) document.documentElement.append(host);
      badge.hidden = !building;
      if (!failure) {
        backdrop.hidden = true;
        dismissed = null;
        return;
      }
      title.textContent = failure.title;
      detail.textContent = failure.detail;
      backdrop.hidden = dismissed === failure.title + failure.detail;
    },
  };
}

function make(tag, className, text) {
  const element = document.createElement(tag);
  if (className) element.className = className;
  if (text) element.textContent = text;
  return element;
}
