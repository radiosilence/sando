// sdo dev's client, injected into every HTML document the dev server
// proxies. It listens on /_sando/events and brings each change into the page
// in place: the page fetches its own URL again and morphs the result into the
// document, so scroll position, form state and Datastar's signals survive.

import { Idiomorph } from "/_sando/idiomorph.js";

const meta = (name, doc = document) =>
  doc.querySelector(`meta[name="${name}"]`)?.getAttribute("content");

// The generation of the site this page shows, and a digest of the scripts it
// was served with: a change to those reloads the page.
let shown = meta("sando-generation");
let served = meta("sando-scripts");
// sdo's own page: "down" while no app runs, "unanswered" when the app did
// not answer this request.
const statusPage = meta("sando-page");
// A page a form's submission rendered: fetching its URL again would not
// render it, so it is left as it is.
const fromForm = meta("sando-form") != null;
// A document that is not HTML is shown in a frame, which reloads.
let frame = document.getElementById("sando-frame");

const overlay = createOverlay();

// What a person has changed in a form, which a fresh render cannot know. A
// radio group counts as one: choosing one radio unchecks the others, which
// receive no event.
const touched = new WeakSet();
const radioGroups = new WeakMap();
for (const type of ["input", "change", "toggle"]) {
  document.addEventListener(
    type,
    ({ target }) => {
      touched.add(target);
      if (target instanceof HTMLInputElement && target.type === "radio" && target.name) {
        const owner = target.form ?? document;
        if (!radioGroups.has(owner)) radioGroups.set(owner, new Set());
        radioGroups.get(owner).add(target.name);
      }
    },
    true,
  );
}
const radioTouched = (element) =>
  element instanceof HTMLInputElement &&
  element.type === "radio" &&
  !!radioGroups.get(element.form ?? document)?.has(element.name);

function onStatus(status) {
  overlay.show(status);
  if (statusPage === "down") {
    if (status.serving) location.reload();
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
  if (fromForm) return;
  const response = await fetch(location.href, { cache: "no-store" });
  const type = response.headers.get("content-type") ?? "";
  if (response.redirected || !type.startsWith("text/html")) return reload();
  const next = new DOMParser().parseFromString(await response.text(), "text/html");
  // The app stopped between the notice and the fetch; its failure is shown.
  if (meta("sando-page", next) != null) return;
  const scripts = meta("sando-scripts", next);
  if (scripts !== served) return reload();
  await swapStylesheets(next);
  Idiomorph.morph(document.documentElement, next.documentElement, {
    head: {
      style: "merge",
      // Scripts are compared above; one added by another script stays.
      shouldRemove: (element) => element.localName !== "script",
    },
    callbacks: {
      // A script that ran stays: scripts are compared above.
      beforeNodeRemoved: (node) => node !== overlay.host && node.localName !== "script",
      beforeNodeMorphed: (old, fresh) => !keptWhole(old, fresh),
      beforeAttributeUpdated: (name, element) => !kept(name, element),
    },
  });
}

// A reload never returns: the page goes.
function reload() {
  location.reload();
  return new Promise(() => {});
}

// Loads each new stylesheet in its place in the cascade, after the one
// before it in the new render, and removes the old ones once the new have
// loaded, so the page is never unstyled in between.
async function swapStylesheets(next) {
  const selector = 'link[rel~="stylesheet"]';
  const current = [...document.head.querySelectorAll(selector)];
  const wantedLinks = [...next.head.querySelectorAll(selector)];
  const byHref = new Map(current.map((link) => [link.getAttribute("href"), link]));
  const loads = [];
  let previous = null;
  for (const link of wantedLinks) {
    const existing = byHref.get(link.getAttribute("href"));
    if (existing) {
      previous = existing;
      continue;
    }
    const fresh = document.importNode(link, true);
    loads.push(
      new Promise((resolve) => {
        fresh.addEventListener("load", resolve, { once: true });
        fresh.addEventListener("error", resolve, { once: true });
        setTimeout(resolve, 3000);
      }),
    );
    if (previous) previous.after(fresh);
    else if (current[0]) current[0].before(fresh);
    else document.head.append(fresh);
    previous = fresh;
  }
  await Promise.all(loads);
  const keep = new Set(wantedLinks.map((link) => link.getAttribute("href")));
  for (const link of current) {
    if (!keep.has(link.getAttribute("href"))) link.remove();
  }
}

// An element that both versions mark for Datastar to leave alone is left as it
// is. One that askamastar keeps is rendered with Datastar's marker beside
// `data-keep`, and in the open page has it only while a patch is applied.
function keptWhole(old, fresh) {
  return (
    old instanceof Element &&
    fresh instanceof Element &&
    fresh.hasAttribute("data-ignore-morph") &&
    (old.hasAttribute("data-ignore-morph") ||
      (old.hasAttribute("data-keep") && fresh.hasAttribute("data-keep")))
  );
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
        (element.type !== "hidden" &&
          control !== null &&
          (touched.has(control) || radioTouched(control))) ||
        !!bound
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

// What sdo has to say over the page: a bar across the top and a badge while
// a build runs, and the error while one stands. It lives in a shadow root, so the page's styles
// cannot reach it, and is styled by a constructed stylesheet, which a
// Content-Security-Policy's style-src does not govern.
function createOverlay() {
  const host = document.createElement("sando-overlay");
  const root = host.attachShadow({ mode: "open" });
  const sheet = new CSSStyleSheet();
  sheet.replaceSync(`
    :host { all: initial; }
    [hidden] { display: none !important; }
    .bar {
      position: fixed; top: 0; left: 0; right: 0; height: 3px; z-index: 2147483647;
      overflow: hidden; pointer-events: none; background: rgba(56, 132, 255, 0.25);
    }
    .bar::after {
      content: ""; position: absolute; top: 0; bottom: 0; left: -40%; width: 40%;
      background: #3884ff; animation: sweep 1.1s ease-in-out infinite;
    }
    @keyframes sweep { to { left: 100%; } }
    .badge {
      position: fixed; left: 12px; bottom: 12px; z-index: 2147483647;
      display: flex; align-items: center; gap: 8px; padding: 6px 12px;
      border-radius: 999px; pointer-events: none;
      background: #3884ff; color: #fff; box-shadow: 0 2px 10px rgba(0, 0, 0, 0.3);
      font: 600 12px/1.2 ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
    }
    .spinner {
      width: 10px; height: 10px; border-radius: 50%;
      border: 2px solid rgba(255, 255, 255, 0.4); border-top-color: #fff;
      animation: spin 0.7s linear infinite;
    }
    @keyframes spin { to { transform: rotate(360deg); } }
    @media (prefers-reduced-motion: reduce) {
      .bar::after { animation: none; left: 0; width: 100%; opacity: 0.6; }
      .spinner { animation: none; }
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

  const bar = make("div", "bar");
  const badge = make("div", "badge");
  badge.append(make("span", "spinner"), make("span", null, "Rebuilding"));
  badge.setAttribute("role", "status");
  const backdrop = make("div", "backdrop");
  const panel = make("div", "panel");
  const title = make("p", "title");
  const detail = make("pre");
  const close = make("button", null, "×");
  close.setAttribute("aria-label", "Dismiss");
  panel.append(close, title, detail);
  backdrop.append(panel);
  // Until the first status says otherwise: a patch can attach it before that.
  bar.hidden = badge.hidden = backdrop.hidden = true;
  root.append(bar, badge, backdrop);

  // A patch of the whole page, as Datastar applies one, removes what the app
  // did not render.
  const attach = () => host.isConnected || document.documentElement.append(host);
  new MutationObserver(attach).observe(document.documentElement, { childList: true });

  let dismissed = null;
  close.addEventListener("click", () => {
    backdrop.hidden = true;
    dismissed = title.textContent + detail.textContent;
  });

  return {
    host,
    show({ building, failure }) {
      attach();
      bar.hidden = badge.hidden = !building;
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
