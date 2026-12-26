import { h } from "preact";
import type { Tool } from "../services/backend.service.ts";

export function ToolPills({
  tools,
  onToggle,
}: {
  tools: Tool[];
  onToggle: (tool: Tool) => void;
}) {
  return (
    <div className="tool-pills" role="group" aria-label="Tools">
      {tools.map((tool) => (
        <button
          key={tool.server}
          className="tool-pill"
          aria-pressed={tool.enabled}
          onClick={() => onToggle(tool)}
        >
          {tool.name}
        </button>
      ))}
    </div>
  );
}
