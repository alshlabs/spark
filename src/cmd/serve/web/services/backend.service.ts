/** A plain-text file attached to a message. */
export type TextFile = { name: string; text: string };

/** Body of POST ./api/chat. */
export type ChatRequest = {
  conversation: string;
  message: string;
  model: string;
  systemPrompt?: string;
  reasoningLevel?: string;
  temperature?: number;
  top_p?: number;
  mcpServers?: string[];
  /** To retry a message: how many completed turns to keep before it. */
  keepTurns?: number;
  /** As base64 data URLs, for models with the capability `image`. */
  images?: string[];
  files?: TextFile[];
  tools?: Array<{
    name: string;
    description: string;
    inputSchema: Record<string, unknown>;
  }>;
};

/** One event of a reply. The server omits empty fields. */
export type ChatEvent =
  | { type: "delta"; text: string }
  | {
      type: "tool_call" | "client_tool_call";
      id?: string;
      name: string;
      arguments?: string;
    }
  | { type: "tool_result"; id?: string; name: string; text?: string }
  /** The chat's generated name; may follow `done`. Only at `/api`. */
  | { type: "title"; text: string }
  /** One line for the tool calls so far; may follow `done`. Only at `/api`. */
  | { type: "summary"; text: string }
  | { type: "error"; text: string }
  | { type: "done" };

/** One change to the user's chats. Ignore unknown types. Only at `/api`. */
export type LiveEvent =
  /** Later changes follow. */
  | { type: "ready"; email: string }
  /** A saved chat is new or changed. */
  | ({ type: "chat" } & SavedChat)
  | { type: "deleted"; id: string };

export type Identity = {
  email: string;
  key_created: boolean;
  /** Names (`Model.modelID`) of the models that read images. */
  imageModels: string[];
};
export type Model = {
  name: string;
  /** The name to show. */
  label: string;
  reasoningLevels: string[];
  /** `image`: reads images in messages. */
  capabilities: string[];
  settings: Pick<ChatRequest, "temperature" | "top_p">;
};
/** A value the user has to set before they can use a tool. */
export type Need = {
  name: string;
  /** The account the user's value belongs to, empty if unknown; `null` until they set one. */
  account: string | null;
  /** Whether the server has a shared value to use until the user sets their own. */
  hasDefault: boolean;
  /** Markdown that tells people how to get a value. */
  description: string | null;
};
export type Tool = {
  name: string;
  /** Its MCP server. */
  server: string;
  /** Whether a new chat starts with it. */
  enabled: boolean;
  needs: Need[];
};
export type Usage = {
  /** When each bucket starts (ISO 8601), oldest first. */
  buckets: string[];
  unit: "hour" | "day" | "week";
  /** In a fixed order, also those without usage; "Other" is last, if present. */
  models: ModelUsage[];
};
export type ModelUsage = {
  name: string;
  /** One per bucket. */
  tokens: number[];
  /** US dollars, one per bucket. */
  cost: number[];
  inputTokens: number;
  /** The part of `inputTokens` read from the provider's cache. */
  cachedTokens: number;
};
export type SavedChat = {
  id: string;
  title: string;
  /** Unix seconds. */
  updatedAt: number;
  /** Only at `/api`. */
  pinned?: boolean;
};
/** A chat's share link and how many of its turns it shows. Only at `/api`. */
export type Share = {
  shareId: string;
  turns: number;
  total: number;
};
/** A shared chat's title and turns, as `GET /api/shared/<shareId>` returns them. Only at `/api`. */
export type SharedChat = {
  title: string;
  turns: SavedTurn[];
};
export type SavedTurn =
  | {
      role: "user";
      text: string;
      /** As data URLs. */
      images?: string[];
      files?: TextFile[];
    }
  | {
      role: "assistant";
      /** One line that says what the tool calls did. Only at `/api`. */
      summary?: string;
      items: Array<
        | { type: "text"; text: string }
        | {
            type: "tool";
            id: string;
            name: string;
            args: string;
            result: string | null;
            client?: boolean;
          }
      >;
    };

/** The server sends something every 15 seconds. */
const SILENCE_LIMIT = 45_000;

/** A failed request, with the server's message if it sent one. */
export class HttpError extends Error {
  readonly status: number;

  constructor(status: number, message: string) {
    super(message || "HTTP " + status);
    this.status = status;
  }
}

/** Yields the server-sent events of `res`; calls `onData` when anything arrives. */
async function* readEvents<T>(
  res: Response,
  onData?: () => void,
): AsyncGenerator<T, void, undefined> {
  if (!res.body) throw new Error("empty response");
  // Not `for await` over the stream: Safari support is too recent.
  const reader = res.body.pipeThrough(new TextDecoderStream()).getReader();
  let buf = "";
  for (;;) {
    const { value, done } = await reader.read();
    if (done) return;
    onData?.();
    buf += value;
    let i;
    while ((i = buf.indexOf("\n\n")) >= 0) {
      const line = buf.slice(0, i);
      buf = buf.slice(i + 2);
      if (line.startsWith("data: ")) yield JSON.parse(line.slice(6));
    }
  }
}

export type IframeConfig = { name: string; mcpServers: string[] };

/**
 * The chat server's HTTP API (docs/iframe.md, docs/api.md). Methods throw on
 * failure, with the server's message if it sent one.
 */
export class BackendService {
  /** Which history the embedded chat's requests are about; the host page chooses it. */
  historyKey = "";
  #base: string;

  /** The frame's base is relative, like every URL in it. */
  constructor(base = "./api") {
    this.#base = base;
  }

  /** The chat's name, and the MCP clients host pages may select. Only at `./api`. */
  async iframeConfig(): Promise<IframeConfig> {
    const res = await fetch(this.#base + "/config", { cache: "no-store" });
    if (!res.ok) throw new Error(`HTTP ${res.status}`);
    const body = await res.json();
    return {
      name: String(body?.name ?? ""),
      mcpServers: Array.isArray(body?.mcpServers)
        ? body.mcpServers.map(String)
        : [],
    };
  }

  /** Also creates the user's key if they have none. Only at `./api`. */
  async identity(): Promise<Identity> {
    const res = await fetch(this.#base + "/me");
    const body = await res.json().catch(() => ({}));
    if (!res.ok) throw new HttpError(res.status, body.error);
    return body;
  }

  /** Settings for the page. Only at `/api`. */
  async config(): Promise<{ title: string }> {
    return (await this.#request(this.#base + "/config")).json();
  }

  /** The signed-in user; `name` is `null` until they choose one. Only at `/api`. */
  async me(): Promise<{ email: string; name: string | null }> {
    return (await this.#request(this.#base + "/me")).json();
  }

  /** Resolves to the name as saved. Only at `/api`. */
  async saveName(name: string): Promise<string> {
    const res = await this.#request(this.#base + "/me", {
      method: "PATCH",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ name }),
    });
    return (await res.json()).name;
  }

  /** The models the user may use. Only at `/api`. */
  async models(): Promise<Model[]> {
    return (await this.#request(this.#base + "/models")).json();
  }

  /** Everything used on the user's key from `since`, the start of a `unit` in `timeZone`. Only at `/api`. */
  async usage(
    since: Date,
    unit: Usage["unit"],
    timeZone: string,
    signal: AbortSignal,
  ): Promise<Usage> {
    const query = new URLSearchParams({
      since: String(Math.floor(since.getTime() / 1000)),
      unit,
      timeZone,
    });
    return (
      await this.#request(`${this.#base}/usage?${query}`, { signal })
    ).json();
  }

  /** The tools the user may use. Only at `/api`. */
  async tools(): Promise<Tool[]> {
    return (await this.#request(this.#base + "/tools")).json();
  }

  /** Saves the user's value for something tools need; resolves to its account. Only at `/api`. */
  async saveVariable(name: string, value: string): Promise<string> {
    const res = await this.#request(this.#variablePath(name), {
      method: "PUT",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ value }),
    });
    return (await res.json()).account;
  }

  /** Only at `/api`. */
  async deleteVariable(name: string): Promise<void> {
    await this.#request(this.#variablePath(name), { method: "DELETE" });
  }

  async conversations(): Promise<SavedChat[]> {
    return (await this.#request(this.#base + "/conversations")).json();
  }

  /** Pinned chats first, then newest first: at most `limit` (up to 50) after skipping `offset`. Only at `/api`. */
  async conversationsPage(offset: number, limit: number): Promise<SavedChat[]> {
    const query = `?offset=${offset}&limit=${limit}`;
    return (await this.#request(this.#base + "/conversations" + query)).json();
  }

  async conversation(
    id: string,
  ): Promise<SavedChat & { mcpServers: string[]; turns: SavedTurn[] }> {
    return (await this.#request(this.#conversationPath(id))).json();
  }

  /** Resolves to the changes as saved: the title may be shortened. Only at `/api`. */
  async updateConversation(
    id: string,
    changes: { title: string } | { pinned: boolean } | { mcpServers: string[] },
  ): Promise<{ title?: string; pinned?: boolean }> {
    const res = await this.#request(this.#conversationPath(id), {
      method: "PATCH",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(changes),
    });
    return res.json();
  }

  async deleteConversation(id: string): Promise<void> {
    await this.#request(this.#conversationPath(id), { method: "DELETE" });
  }

  /** The chat's share link, or `null` if it isn't shared. Only at `/api`. */
  async conversationShare(id: string): Promise<Share | null> {
    return (await this.#request(this.#conversationPath(id) + "/share")).json();
  }

  /** Shares every saved turn; keeps the link if the chat is already shared. Only at `/api`. */
  async shareConversation(id: string): Promise<Share> {
    return (
      await this.#request(this.#conversationPath(id) + "/share", {
        method: "PUT",
      })
    ).json();
  }

  /** Stops sharing the chat, also if it wasn't shared. Only at `/api`. */
  async unshareConversation(id: string): Promise<void> {
    await this.#request(this.#conversationPath(id) + "/share", {
      method: "DELETE",
    });
  }

  /** A shared chat's title and turns. Only at `/api`. */
  async sharedChat(shareId: string): Promise<SharedChat> {
    return (await this.#request(this.#sharedPath(shareId))).json();
  }

  /** Copies a shared chat's turns into the user's chat `id`. Only at `/api`. */
  async forkSharedChat(
    shareId: string,
    id: string,
    turns: number,
    mcpServers: string[],
  ): Promise<void> {
    await this.#request(this.#sharedPath(shareId) + "/fork", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ id, turns, mcpServers }),
    });
  }

  /** Hands a client tool's result to the turn waiting for it. */
  async sendToolResult(
    conversation: string,
    id: string,
    content: string,
    signal: AbortSignal,
  ): Promise<void> {
    await this.#postJson(
      this.#base + "/tool-result",
      { conversation, id, content },
      signal,
    );
  }

  /** The saved chats with `text` in their title or messages: the newest 8. Only at `/api`. */
  async search(text: string, signal: AbortSignal): Promise<SavedChat[]> {
    return (
      await this.#postJson(this.#base + "/search", { text }, signal)
    ).json();
  }

  /** Sends a message and yields the reply's events; abort `signal` to stop it. */
  async *chat(
    body: ChatRequest,
    signal: AbortSignal,
  ): AsyncGenerator<ChatEvent, void, undefined> {
    const res = await this.#postJson(this.#base + "/chat", body, signal);
    yield* readEvents(res);
  }

  /** Changes to the user's chats, until the connection ends or falls silent. Only at `/api`. */
  async *events(): AsyncGenerator<LiveEvent, void, undefined> {
    const silent = new AbortController();
    let timer: number | undefined;
    const heard = () => {
      clearTimeout(timer);
      timer = window.setTimeout(() => silent.abort(), SILENCE_LIMIT);
    };
    heard();
    try {
      const res = await this.#request(this.#base + "/events", {
        signal: silent.signal,
      });
      yield* readEvents<LiveEvent>(res, heard);
    } finally {
      clearTimeout(timer);
    }
  }

  async #request(path: string, init?: RequestInit): Promise<Response> {
    const headers = new Headers(init?.headers);
    if (this.historyKey) headers.set("X-Chat-History-Key", this.historyKey);
    const res = await fetch(path, { ...init, headers });
    if (!res.ok) throw new HttpError(res.status, (await res.text()).trim());
    return res;
  }

  #postJson(
    path: string,
    body: unknown,
    signal: AbortSignal,
  ): Promise<Response> {
    return this.#request(path, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(body),
      signal,
    });
  }

  #variablePath(name: string): string {
    return `${this.#base}/variables/${encodeURIComponent(name)}`;
  }

  #conversationPath(id: string): string {
    return `${this.#base}/conversations/${encodeURIComponent(id)}`;
  }

  #sharedPath(shareId: string): string {
    return `${this.#base}/shared/${encodeURIComponent(shareId)}`;
  }
}
