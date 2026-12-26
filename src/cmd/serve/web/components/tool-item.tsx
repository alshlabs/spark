import { h } from "preact";
import { useState } from "preact/hooks";

/** A tool call in a reply's timeline; result is null while it runs. */
export type ToolStep = {
  type: "tool";
  id: string;
  name: string;
  args: string;
  result: string | null;
  client?: boolean;
  confirm?: "pending" | "allowed" | "denied";
  decide?: ((allowed: boolean) => void) | null;
};

// The server prefixes tools with their MCP server: "web_search-web_search_exa".
function toolLabel(name: string): string {
  const i = name.indexOf("-");
  return i >= 0 ? name.slice(i + 1) : name;
}

function toolSummary(args: string): string {
  try {
    const a = JSON.parse(args || "{}");
    const v = Object.values(a ?? {}).find((x) => typeof x === "string");
    return typeof v === "string" ? v : "";
  } catch {
    return args || "";
  }
}

function prettyArgs(args: string): string {
  try {
    return JSON.stringify(JSON.parse(args || "{}"), null, 2);
  } catch {
    return args || "";
  }
}

// Collapsed by default: only the name, a one-line summary and the caret.
// Arguments and result show only when expanded.
export function ToolItem({ item }: { item: ToolStep }) {
  const [open, setOpen] = useState(false);
  const result = item.result;
  const state =
    result === null ? "running" : /^error:/i.test(result) ? "failed" : "done";
  return (
    <li className={"step tool " + state}>
      <button
        className="tool-head"
        aria-expanded={open}
        onClick={() => setOpen(!open)}
      >
        <span className="tool-name">{toolLabel(item.name)}</span>
        <span className="tool-arg">{toolSummary(item.args)}</span>
        {result === null && (
          <span className="muted">
            {item.confirm === "pending" ? "needs your OK" : "running…"}
          </span>
        )}
        <span className={"chev" + (open ? " up" : "")} aria-hidden="true">
          ⌄
        </span>
      </button>
      {item.confirm === "pending" && (
        <div className="tool-confirm">
          <div>
            Allow <strong>{item.name}</strong> to run with these arguments?
          </div>
          <pre className="code">{prettyArgs(item.args)}</pre>
          <div className="tool-confirm-buttons">
            <button className="btn allow" onClick={() => item.decide?.(true)}>
              Allow
            </button>
            <button className="btn deny" onClick={() => item.decide?.(false)}>
              Deny
            </button>
          </div>
        </div>
      )}
      {open && (
        <div className="tool-body">
          <div className="tool-label">Arguments</div>
          <pre className="code">{prettyArgs(item.args)}</pre>
          <div className="tool-label">Result</div>
          {result === null ? (
            <div className="muted">Waiting for the result…</div>
          ) : (
            <pre className="code numbered">
              {result.split("\n").map((l, i) => (
                <span className="ln" data-n={i + 1}>
                  {l || " "}
                </span>
              ))}
            </pre>
          )}
        </div>
      )}
    </li>
  );
}
