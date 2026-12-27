import { marked } from "https://esm.sh/marked@15";

const DOCS = [
  { title: "Overview", md: "docs/README.md", path: "" },
  { title: "Configuration", md: "docs/CONFIGURATION.md", path: "configuration" },
  { title: "Embedding", md: "docs/EMBEDDING.md", path: "embedding" },
  { title: "API reference", md: "docs/API_REFERENCE.md", path: "api-reference" },
];

// The site can be hosted under a prefix, such as /spark/ on GitHub Pages.
const BASE = new URL(".", import.meta.url);
for (const doc of DOCS) {
  doc.url = new URL(doc.path, BASE);
  doc.mdUrl = new URL(doc.md, BASE);
}

const nav = document.getElementById("nav");
const content = document.getElementById("content");
const share = document.getElementById("share");
const raw = document.getElementById("raw");
const alternate = document.getElementById("alternate");

for (const doc of DOCS) {
  const link = document.createElement("a");
  link.href = doc.url;
  link.textContent = doc.title;
  nav.append(link);
}

let current;

function findDoc(url) {
  const path = url.pathname.replace(/index\.html$/, "");
  return DOCS.find((d) => d.url.origin === url.origin && d.url.pathname === path);
}

function scrollToHash() {
  const target = document.getElementById(decodeURIComponent(location.hash.slice(1)));
  if (target) target.scrollIntoView();
  else scrollTo(0, 0);
}

async function render() {
  const doc = findDoc(location);
  // Only the hash changed: the browser does the scrolling.
  if (doc && doc === current) return;
  current = doc;

  document.title = `${doc?.title ?? "Page not found"} · Spark agent docs`;
  for (const link of nav.children) link.ariaCurrent = link.href === doc?.url.href ? "page" : null;

  // Without a match, the toolbar offers the overview.
  const { mdUrl } = doc ?? DOCS[0];
  raw.href = alternate.href = mdUrl;
  for (const el of document.querySelectorAll(".doc-url")) el.textContent = mdUrl;

  if (!doc) {
    content.textContent = "Page not found.";
    return;
  }

  let html;
  try {
    const response = await fetch(mdUrl);
    if (!response.ok) throw new Error(response.status);
    html = marked.parse(await response.text());
  } catch (error) {
    if (doc === current) content.textContent = `Could not load ${doc.md}: ${error.message}`;
    return;
  }
  // The reader moved on while this doc was loading.
  if (doc !== current) return;
  content.innerHTML = html;

  const seen = new Map();
  for (const heading of content.querySelectorAll("h1, h2, h3, h4, h5, h6")) {
    const base = heading.textContent.toLowerCase().trim().replace(/[^\p{L}\p{N}\s_-]/gu, "").replace(/\s/g, "-");
    const count = seen.get(base) ?? 0;
    seen.set(base, count + 1);
    heading.id = count ? `${base}-${count}` : base;
  }

  for (const link of content.querySelectorAll("a[href]")) {
    const href = link.getAttribute("href");
    if (href.startsWith("#")) continue;
    const target = new URL(href, mdUrl);
    const linked = DOCS.find((d) => d.mdUrl.href === target.origin + target.pathname);
    link.href = linked ? linked.url + target.hash : target;
  }

  scrollToHash();
}

document.addEventListener("click", (event) => {
  if (event.defaultPrevented || event.ctrlKey || event.metaKey || event.shiftKey || event.altKey) return;
  const link = event.target.closest("a[href]");
  if (!link) return;
  const doc = findDoc(new URL(link.href));
  if (!doc || (doc === current && link.hash)) return;
  event.preventDefault();
  if (link.href !== location.href) history.pushState(null, "", link.href);
  if (doc === current) scrollTo(0, 0);
  else render();
});

share.addEventListener("click", async () => {
  const url = raw.href;
  try {
    await navigator.clipboard.writeText(url);
    share.textContent = "Link copied";
  } catch {
    prompt("Copy this link for your agent:", url);
  }
  setTimeout(() => (share.textContent = "Share with agent"), 2000);
});

addEventListener("popstate", render);
render();
