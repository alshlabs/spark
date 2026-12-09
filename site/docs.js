import { marked } from "https://esm.sh/marked@15";

const DOCS = [
  { title: "Overview", md: "llms/README.md", html: "index.html" },
  { title: "Workflows", md: "llms/WORKFLOWS.md", html: "workflows.html" },
  { title: "Testing", md: "llms/TESTING.md", html: "testing.html" },
  { title: "API reference", md: "llms/API_REFERENCE.md", html: "api-reference.html" },
];

const current = document.body.dataset.doc;
const mdUrl = new URL(current, location.href).href;

const nav = document.getElementById("nav");
for (const doc of DOCS) {
  const link = document.createElement("a");
  link.href = doc.html;
  link.textContent = doc.title;
  if (doc.md === current) link.setAttribute("aria-current", "page");
  nav.append(link);
}

for (const el of document.querySelectorAll(".doc-url")) el.textContent = mdUrl;

const share = document.getElementById("share");
share.addEventListener("click", async () => {
  try {
    await navigator.clipboard.writeText(mdUrl);
    share.textContent = "Link copied";
  } catch {
    prompt("Copy this link for your agent:", mdUrl);
  }
  setTimeout(() => (share.textContent = "Share with agent"), 2000);
});

const content = document.getElementById("content");
const response = await fetch(current);
if (!response.ok) {
  content.textContent = `Could not load ${current}: ${response.status}`;
} else {
  content.innerHTML = marked.parse(await response.text());

  const seen = new Map();
  for (const heading of content.querySelectorAll("h1, h2, h3, h4, h5, h6")) {
    const base = heading.textContent.toLowerCase().trim().replace(/[^\p{L}\p{N}\s_-]/gu, "").replace(/\s/g, "-");
    const count = seen.get(base) ?? 0;
    seen.set(base, count + 1);
    heading.id = count ? `${base}-${count}` : base;
  }

  const docDir = new URL(".", mdUrl);
  for (const link of content.querySelectorAll("a[href]")) {
    const target = new URL(link.getAttribute("href"), docDir);
    const doc = DOCS.find((d) => new URL(d.md, location.href).pathname === target.pathname);
    if (doc) link.href = doc.html + target.hash;
  }

  if (location.hash) document.getElementById(decodeURIComponent(location.hash.slice(1)))?.scrollIntoView();
}
