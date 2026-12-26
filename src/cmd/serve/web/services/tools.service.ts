import { rx } from "../libs/rx.ts";
import type { BackendService, Need, Tool } from "./backend.service.ts";

/** The tools a new chat can use, and which of them are on. */
export class ToolsService {
  @rx accessor available: Tool[] = [];
  /** Why `available` could not be loaded. */
  @rx accessor error = "";
  /** Whether loading `available` has finished, even if it failed. */
  @rx accessor loaded = false;
  #backend: BackendService;
  #loading: Promise<void> | undefined;

  constructor(backend: BackendService) {
    this.#backend = backend;
  }

  load() {
    this.#loading = this.#load();
  }

  /** The MCP servers that are on; none until the list has loaded. */
  selected(): string[] {
    return this.available
      .filter(({ enabled }) => enabled)
      .map(({ server }) => server);
  }

  /** `servers` without those the user can't use, or can't use yet. */
  async usable(servers: string[]): Promise<string[]> {
    await this.#loading;
    if (this.error) return servers;
    return servers.filter((server) =>
      this.available.some((tool) => tool.server === server && isReady(tool)),
    );
  }

  toggle(server: string) {
    this.available = this.available.map((tool) =>
      tool.server === server ? { ...tool, enabled: !tool.enabled } : tool,
    );
  }

  /** Everything tools need from the user, each with the names of those tools. */
  get needs(): Array<Need & { tools: string[] }> {
    const needs = new Map<string, Need & { tools: string[] }>();
    for (const tool of this.available) {
      for (const need of tool.needs) {
        const tools = needs.get(need.name)?.tools ?? [];
        needs.set(need.name, { ...need, tools: [...tools, tool.name] });
      }
    }
    return [...needs.values()];
  }

  /** Saves the user's value for a need. Throws if it can't be. */
  async save(name: string, value: string) {
    this.#setAccount(name, await this.#backend.saveVariable(name, value));
  }

  /** Removes the user's value for a need. Throws if it can't be. */
  async remove(name: string) {
    await this.#backend.deleteVariable(name);
    this.#setAccount(name, null);
  }

  async #load() {
    try {
      this.available = await this.#backend.tools();
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    } finally {
      this.loaded = true;
    }
  }

  #setAccount(name: string, account: string | null) {
    this.available = this.available.map((tool) => {
      const needs = tool.needs.map((need) =>
        need.name === name ? { ...need, account } : need,
      );
      return {
        ...tool,
        needs,
        enabled: tool.enabled && isReady({ needs }),
      };
    });
  }
}

/** Whether the user has set everything the tool needs. */
export function isReady({ needs }: Pick<Tool, "needs">): boolean {
  return needs.every(({ account }) => account !== null);
}
