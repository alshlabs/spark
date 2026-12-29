import { Fragment, h } from "preact";
import type { Turn } from "../services/chats.service.ts";
import { Activity } from "./activity.tsx";
import { CopyButton } from "./copy-button.tsx";
import { FileChip } from "./file-chip.tsx";
import { Icon } from "./icon.tsx";
import { Markdown } from "./markdown.tsx";

type Item = (Turn & { role: "assistant" })["items"][number];

/** Named "<MCP client>-<tool>". */
const toolName = (name: string) => name.slice(name.indexOf("-") + 1);

/**
 * How many of a reply's items are working steps; the rest is the answer. Text
 * is a step if a tool call follows it, which isn't known while it streams:
 * after a tool call, text counts as a step until it outgrows a short remark.
 */
function countSteps(items: Item[], streaming: boolean) {
  const steps = items.findLastIndex((item) => item.type === "tool") + 1;
  const next = items[steps];
  const remark =
    next?.type === "text" &&
    next.text.length <= 200 &&
    !next.text.trim().includes("\n");
  return streaming && steps > 0 && remark ? items.length : steps;
}

/** One line for the collapsed steps: the current one, or at the end the server's summary or a count. */
function stepsSummary(steps: Item[], working: boolean, summary?: string) {
  const last = steps.at(-1);
  if (working && last?.type === "text") return last.text.replace(/[*`#]/g, "");
  if (working && last?.type === "tool")
    return last.result === null ? `Using ${toolName(last.name)}` : "Thinking…";
  if (summary) return summary;
  const tools = steps.filter((item) => item.type === "tool");
  return tools.length === 1
    ? `Used ${toolName(tools[0].name)}`
    : `Used ${tools.length} tools`;
}

/** The turns of a chat; the last reply can be tried again when `onRetry` is given. */
export function Messages({
  turns,
  replying,
  onRetry,
}: {
  turns: Turn[];
  replying: boolean;
  onRetry?: () => void;
}) {
  return (
    <>
      {turns.map((turn, i) => {
        if (turn.role === "user")
          return (
            <div className="conversation-user">
              {turn.images?.map((image, n) => (
                <img src={image} alt={`Attached image ${n + 1}`} />
              ))}
              {turn.files?.map((file) => (
                <FileChip name={file.name} />
              ))}
              <Markdown text={turn.text} />
            </div>
          );
        const streaming = replying && i === turns.length - 1;
        const last = turn.items.at(-1);
        const count = countSteps(turn.items, streaming);
        const steps = turn.items.slice(0, count);
        const answer = turn.items.slice(count);
        const working = streaming && answer.length === 0;
        const text = answer
          .flatMap((item) => (item.type === "text" ? [item.text] : []))
          .join("\n\n");
        const show = (item: Item) => {
          if (item.type === "text")
            return (
              <Markdown
                text={item.text}
                streaming={streaming && item === last}
              />
            );
          const running = streaming && item.result === null;
          return (
            <Activity
              summary={(running ? "Using " : "Used ") + toolName(item.name)}
              request={item.args}
              response={item.result ?? undefined}
            />
          );
        };
        return (
          <div className="conversation-reply">
            {steps.length > 0 && (
              // Opens by itself only if the reply ended without an answer.
              <details
                className="activity"
                open={!streaming && answer.length === 0}
              >
                <summary>
                  <span
                    className={
                      "conversation-step" +
                      (working ? " conversation-working" : "")
                    }
                  >
                    {stepsSummary(steps, working, turn.summary)}
                  </span>
                  <Icon name="chevron" size={12} />
                </summary>
                <div className="conversation-steps">{steps.map(show)}</div>
              </details>
            )}
            {answer.map(show)}
            {streaming && !last && (
              <p className="conversation-thinking">Thinking…</p>
            )}
            {turn.error && (
              <p className="conversation-error" role="alert">
                {turn.error}
              </p>
            )}
            {!streaming && (
              <div className="conversation-actions">
                {text && <CopyButton text={text} />}
                {onRetry && i === turns.length - 1 && (
                  <button aria-label="Try again" onClick={onRetry}>
                    <Icon name="retry" size={14} />
                  </button>
                )}
              </div>
            )}
          </div>
        );
      })}
    </>
  );
}
