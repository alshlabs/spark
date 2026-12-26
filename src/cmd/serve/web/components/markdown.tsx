// Markdown for chat replies: marked (GitHub-flavoured) → DOMPurify.
//
// Replies contain model output and text the tools fetched from the web, and
// this page runs on the host's origin (e.g. the wiki, with the user's
// session), so the HTML is treated as hostile:
// - raw HTML in the markdown is shown as text, never interpreted;
// - images become plain links (an image URL loads by itself and could carry
//   conversation text to another site);
// - DOMPurify then keeps only formatting tags and http(s)/mailto links,
//   which open in a new tab without a referrer.
// A fenced `chart` block is drawn by chart.tsx, from checked data only, and a
// `mermaid` block by diagram.tsx, as an image.
import { h, Fragment } from "preact";
import { useMemo } from "preact/hooks";
import { Marked, type Token } from "marked";
import DOMPurify from "dompurify";
import { Chart, type ChartData, parseChart } from "./chart.tsx";
import { Diagram, DiagramPending } from "./diagram.tsx";

const ESCAPES: Record<string, string> = {
  "&": "&amp;",
  "<": "&lt;",
  ">": "&gt;",
  '"': "&quot;",
  "'": "&#39;",
};
const escapeHtml = (s: string) =>
  String(s).replace(/[&<>"']/g, (c) => ESCAPES[c] ?? c);

const marked = new Marked({
  gfm: true,
  breaks: true, // chat text: single newlines are line breaks
  renderer: {
    html({ text }) {
      return escapeHtml(text);
    },
    image({ href, text }) {
      const label = text || href;
      return /^https?:\/\//i.test(href || "")
        ? `<a href="${escapeHtml(href)}">${escapeHtml(label)}</a>`
        : escapeHtml(label);
    },
  },
});

const purify = DOMPurify(window);
purify.addHook("afterSanitizeAttributes", (node) => {
  if (node.tagName === "A") {
    node.setAttribute("target", "_blank");
    node.setAttribute("rel", "noopener noreferrer");
  }
});
const PURIFY = {
  ALLOWED_TAGS: [
    "p",
    "br",
    "hr",
    "strong",
    "em",
    "del",
    "code",
    "pre",
    "blockquote",
    "ul",
    "ol",
    "li",
    "a",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "table",
    "thead",
    "tbody",
    "tr",
    "th",
    "td",
  ],
  ALLOWED_ATTR: ["href", "title", "align", "start"],
  ALLOWED_URI_REGEXP: /^(?:https?:|mailto:)/i,
};

type Segment = {
  html: string;
  /** Set for a `chart` block; null if it is not a valid chart (yet). */
  chart?: ChartData | null;
  /** Set for a `mermaid` block: its text, or null if it has no end (yet). */
  diagram?: string | null;
};

const toHtml = (tokens: Token[]) =>
  purify.sanitize(marked.parser(tokens), PURIFY);

/** Markdown → sanitised HTML, split at its top-level `chart` and `mermaid` blocks. */
function renderMarkdown(text: string): Segment[] {
  const segments: Segment[] = [];
  let run: Token[] = [];
  const endRun = () => {
    if (run.length) segments.push({ html: toHtml(run) });
    run = [];
  };
  for (const token of marked.lexer(text || "")) {
    if (token.type === "code" && token.lang?.trim() === "chart") {
      endRun();
      segments.push({ html: toHtml([token]), chart: parseChart(token.text) });
    } else if (token.type === "code" && token.lang?.trim() === "mermaid") {
      endRun();
      const ended = /\n {0,3}(`{3,}|~{3,})\s*$/.test(token.raw);
      segments.push({
        html: toHtml([token]),
        diagram: ended ? token.text : null,
      });
    } else run.push(token);
  }
  endRun();
  return segments;
}

/** `streaming`: more text may follow, so a chart or diagram at the end can be incomplete. */
export function Markdown({
  text,
  streaming,
}: {
  text: string;
  streaming?: boolean;
}) {
  const segments = useMemo(() => renderMarkdown(text), [text]);
  return (
    <>
      {segments.map(({ html, chart, diagram }, i) => {
        const pending = streaming && i === segments.length - 1;
        if (chart) return <Chart key={i} chart={chart} />;
        if (chart === null && pending)
          return (
            <div key={i} className="chart chart-card chart-pending">
              Drawing chart…
            </div>
          );
        if (diagram === null && pending)
          return (
            <figure key={i} className="diagram chart-card">
              <DiagramPending />
            </figure>
          );
        const markdown = (
          <div
            key={i}
            className="md"
            dangerouslySetInnerHTML={{ __html: html }}
          ></div>
        );
        if (diagram)
          return (
            <Diagram key={i} source={diagram}>
              {markdown}
            </Diagram>
          );
        return markdown;
      })}
    </>
  );
}
