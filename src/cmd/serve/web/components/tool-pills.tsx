import { h } from "preact";
import type { Tool } from "../services/backend.service.ts";
import { usesDefault } from "../services/tools.service.ts";

export function ToolPills({
  tools,
  onToggle,
  onSetUp,
}: {
  tools: Tool[];
  onToggle: (tool: Tool) => void;
  onSetUp: () => void;
}) {
  return (
    <div className="tool-pills" role="group" aria-label="Tools">
      {tools.map((tool) => {
        const toggle = (
          <button
            key={tool.server}
            className="tool-pill"
            aria-pressed={tool.enabled}
            onClick={() => onToggle(tool)}
          >
            {tool.name}
          </button>
        );
        return usesDefault(tool) ? (
          <div key={tool.server} className="tool-split">
            {toggle}
            <button
              className="tool-pill"
              aria-label={`Add token for ${tool.name}`}
              onClick={onSetUp}
            >
              Add token
            </button>
          </div>
        ) : (
          toggle
        );
      })}
    </div>
  );
}
