import { Fragment, h } from "preact";
import { useId } from "preact/hooks";
import { Icon } from "./icon.tsx";
import { moveFocus } from "./option-menu.tsx";
import { isReady } from "../services/tools.service.ts";
import type { Tool } from "../services/backend.service.ts";

/** A button that names the tools that are on and opens a list to switch them. */
export function ToolMenu({
  tools,
  selected,
  error,
  saveError,
  replying,
  onToggle,
  onSetUp,
}: {
  tools: Tool[];
  /** The MCP servers of the tools that are on. */
  selected: string[];
  /** Why `tools` could not be loaded. */
  error: string;
  /** Why the last change could not be saved. */
  saveError: string;
  /** A reply is streaming, which changes don't affect. */
  replying: boolean;
  onToggle: (id: string) => void;
  /** Opens the place to set what a tool needs. */
  onSetUp: () => void;
}) {
  const id = useId();
  const on = tools.filter(
    (tool) => selected.includes(tool.server) && isReady(tool),
  );
  const names = on.slice(0, 2).map(({ name }) => name);
  const more = on.length > 2 ? ` +${on.length - 2}` : "";
  if (!error && tools.length === 0) return null;

  return (
    <div className="option-menu tool-menu">
      <button aria-haspopup="menu" popovertarget={id}>
        {error ? (
          <span>Tools unavailable</span>
        ) : on.length === 0 ? (
          <span>No tools</span>
        ) : (
          <>
            <span className="tool-menu-names">
              Tools: {names.join(", ") + more}
            </span>
            <span className="tool-menu-count">Tools · {on.length}</span>
          </>
        )}
        <Icon name="chevron" size={12} />
      </button>
      <div
        id={id}
        className="option-menu-items"
        popover="auto"
        role="menu"
        aria-label="Tools"
        tabIndex={-1}
        onKeyDown={moveFocus}
        onToggle={(e) => {
          if (e.newState === "open") e.currentTarget.focus();
        }}
      >
        {error && <p role="alert">{error}</p>}
        {tools.map((tool) =>
          isReady(tool) ? (
            <button
              key={tool.server}
              role="menuitemcheckbox"
              aria-checked={selected.includes(tool.server)}
              onClick={() => onToggle(tool.server)}
            >
              {tool.name}
            </button>
          ) : (
            <button
              key={tool.server}
              className="tool-menu-set-up"
              role="menuitem"
              popovertarget={id}
              popovertargetaction="hide"
              onClick={onSetUp}
            >
              {tool.name} <small>Set up</small>
            </button>
          ),
        )}
        {saveError && (
          <p role="alert">Unable to save this change: {saveError}</p>
        )}
        {replying && <p>Changes apply after this reply</p>}
      </div>
    </div>
  );
}
