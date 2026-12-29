import { rx } from "../libs/rx.ts";
import type {
  BackendService,
  ChatRequest,
  SavedChat,
  SavedTurn,
} from "./backend.service.ts";
import type { ModelsService } from "./models.service.ts";
import type { ToolsService } from "./tools.service.ts";

const PAGE_SIZE = 35;

/** `error` says why a reply failed or stopped. */
export type Turn = SavedTurn & { error?: string };

/** What is sent with a message's text. */
type Attached = Pick<ChatRequest, "images" | "files">;
type ChatOptions = Omit<
  ChatRequest,
  "conversation" | "message" | "keepTurns" | keyof Attached
>;

const errorMessage = (err: unknown) =>
  err instanceof Error ? err.message : String(err);

/** One chat. It outlives its page, so a reply keeps streaming while another page is open. */
export class Chat {
  readonly id: string;
  @rx accessor title = "";
  @rx accessor pinned = false;
  /** When the chat was last saved, in Unix seconds; 0 if it isn't yet. */
  updatedAt = 0;
  @rx accessor turns: Turn[] = [];
  @rx accessor status: "loading" | "failed" | "ready" | "replying" = "ready";
  /** Why the chat could not be loaded. */
  @rx accessor error = "";
  /** The MCP clients the next message can use. */
  @rx accessor mcpServers: string[] = [];
  /** Why the last change to `mcpServers` could not be saved. It still applies. */
  @rx accessor toolsError = "";
  /** Whether the server has the chat: it is saved with its first complete reply. */
  #saved = false;
  #toolsChanged = false;
  #savingTools = Promise.resolve();
  #backend: BackendService;
  #onNamed: (title: string) => void;
  #abort: AbortController | null = null;

  /** `onNamed` gets the name the server gives a new chat. */
  constructor(
    backend: BackendService,
    id: string,
    onNamed: (title: string) => void,
  ) {
    this.#backend = backend;
    this.#onNamed = onNamed;
    this.id = id;
  }

  async load() {
    this.status = "loading";
    try {
      const saved = await this.#backend.conversation(this.id);
      this.title = saved.title;
      this.pinned = !!saved.pinned;
      this.updatedAt = saved.updatedAt;
      this.mcpServers = saved.mcpServers;
      this.turns = saved.turns;
      this.#saved = true;
      this.status = "ready";
    } catch (err) {
      this.error = errorMessage(err);
      this.status = "failed";
    }
  }

  async send(
    message: string,
    attached: Attached,
    options: Promise<ChatOptions>,
    keepTurns?: number,
  ) {
    const reply: Turn & { role: "assistant" } = {
      role: "assistant",
      items: [],
    };
    this.title ||= message.slice(0, 80);
    this.turns = [
      ...this.turns,
      { role: "user", text: message, ...attached },
      reply,
    ];
    this.status = "replying";
    const abort = new AbortController();
    this.#abort = abort;
    // The stream may stay open for the chat's name or a summary, while the next reply runs.
    let finished = false;
    try {
      const events = this.#backend.chat(
        {
          conversation: this.id,
          message,
          ...attached,
          keepTurns,
          ...(await options),
        },
        abort.signal,
      );
      for await (const event of events) {
        if (event.type === "delta") {
          const last = reply.items.at(-1);
          if (last?.type === "text") last.text += event.text;
          else reply.items.push({ type: "text", text: event.text });
        } else if (event.type === "tool_call") {
          reply.summary = undefined;
          reply.items.push({
            type: "tool",
            id: event.id ?? "",
            name: event.name,
            args: event.arguments ?? "",
            result: null,
          });
        } else if (event.type === "tool_result") {
          const call = reply.items.findLast(
            (item) => item.type === "tool" && item.id === (event.id ?? ""),
          );
          if (call?.type === "tool") call.result = event.text ?? "";
        } else if (event.type === "title") {
          this.#onNamed(event.text);
        } else if (event.type === "summary") {
          reply.summary = event.text;
        } else {
          if (event.type === "error") reply.error = event.text;
          else {
            this.#saved = true;
            this.#saveTools();
          }
          finished = true;
          this.status = "ready";
        }
        this.turns = [...this.turns];
      }
    } catch (err) {
      if (!finished)
        reply.error = abort.signal.aborted ? "Stopped" : errorMessage(err);
    }
    if (!finished && this.status === "replying") this.status = "ready";
  }

  /** Replaces the last reply with a new one to the same message. */
  async retry(options: Promise<ChatOptions>) {
    const question = this.turns.at(-2);
    if (this.status !== "ready" || question?.role !== "user") return;
    this.turns = this.turns.slice(0, -2);
    // The server doesn't keep turns that failed or were stopped.
    const kept = this.turns.filter(
      (turn) => turn.role === "assistant" && !turn.error,
    ).length;
    await this.send(
      question.text,
      { images: question.images, files: question.files },
      options,
      kept,
    );
  }

  toggleTool(id: string) {
    this.mcpServers = this.mcpServers.includes(id)
      ? this.mcpServers.filter((server) => server !== id)
      : [...this.mcpServers, id];
    this.#toolsChanged = true;
    this.#saveTools();
  }

  /** One at a time, so that the latest change is saved last. */
  #saveTools() {
    this.#savingTools = this.#savingTools.then(async () => {
      if (!this.#saved || !this.#toolsChanged) return;
      this.#toolsChanged = false;
      try {
        await this.#backend.updateConversation(this.id, {
          mcpServers: this.mcpServers,
        });
        this.toolsError = "";
      } catch (err) {
        this.#toolsChanged = true;
        this.toolsError = errorMessage(err);
      }
    });
  }

  stop() {
    this.#abort?.abort();
  }

  /** The page can no longer use the chat. */
  deleted() {
    this.stop();
    this.error = "it was deleted";
    this.status = "failed";
  }
}

/** The server's order: pinned chats first, then newest first. */
const inOrder = (a: SavedChat, b: SavedChat) =>
  Number(!!b.pinned) - Number(!!a.pinned) ||
  b.updatedAt - a.updatedAt ||
  (a.id < b.id ? -1 : 1);

/** The first of the user's saved chats, a page more with each `load`. */
export class ChatList {
  /** Pinned chats first, then newest first. */
  @rx accessor chats: SavedChat[] = [];
  /** Whether `load` would find more. */
  @rx accessor hasMore = false;
  @rx accessor loading = true;
  /** Why the chats could not be loaded. */
  @rx accessor error = "";
  #backend: BackendService;
  #pageSize: number;
  #isUnsaved: (id: string) => boolean;
  #limit = 0;
  /** What is being fetched may be out of date. */
  #stale = false;
  #fetching: Promise<void> | null = null;

  /** Listed chats that `isUnsaved` stay as they are when the list is fetched. */
  constructor(
    backend: BackendService,
    pageSize: number,
    isUnsaved: (id: string) => boolean = () => false,
  ) {
    this.#backend = backend;
    this.#pageSize = pageSize;
    this.#isUnsaved = isUnsaved;
  }

  /** Adds the next page, or tries again if the last fetch failed. */
  load(): Promise<void> {
    if (!this.error) this.#limit += this.#pageSize;
    return this.refresh();
  }

  /** Fetches the pages loaded so far again. */
  refresh(): Promise<void> {
    this.#stale = true;
    return (this.#fetching ??= this.#fetch());
  }

  /** Adds or replaces a chat, unless it belongs on a later page. */
  update({ id, title, updatedAt, pinned }: SavedChat) {
    this.#stale = true;
    const chat = { id, title, updatedAt, pinned };
    const others = this.chats.filter((other) => other.id !== id);
    const last = this.chats.at(-1);
    const listed = others.length < this.chats.length;
    if (!listed && this.hasMore && last && inOrder(last, chat) < 0) return;
    this.chats = [...others, chat].sort(inOrder);
  }

  remove(id: string) {
    this.#stale = true;
    this.chats = this.chats.filter((chat) => chat.id !== id);
  }

  async #fetch() {
    this.loading = true;
    this.error = "";
    try {
      while (this.#stale) {
        this.#stale = false;
        const saved: SavedChat[] = [];
        let hasMore = true;
        while (hasMore && saved.length < this.#limit) {
          // One extra, to know whether there are more.
          const page = await this.#backend.conversationsPage(
            saved.length,
            this.#pageSize + 1,
          );
          hasMore = page.length > this.#pageSize;
          saved.push(...page.slice(0, this.#pageSize));
        }
        if (this.#stale) continue;
        const unsaved = this.chats.filter((chat) => this.#isUnsaved(chat.id));
        // By id: a chat can move between pages while they are fetched.
        const chats = new Map(
          [...saved, ...unsaved].map((chat) => [chat.id, chat]),
        );
        this.chats = [...chats.values()].sort(inOrder);
        this.hasMore = hasMore;
      }
    } catch (err) {
      this.error = errorMessage(err);
    }
    this.loading = false;
    this.#fetching = null;
  }
}

/** The user's chats. */
export class ChatsService {
  /** The latest saved chats, and those started since. */
  readonly recents: ChatList;
  #lists = new Set<ChatList>();
  #chats = new Map<string, Chat>();
  #backend: BackendService;
  #models: ModelsService;
  #tools: ToolsService;

  constructor(
    backend: BackendService,
    models: ModelsService,
    tools: ToolsService,
  ) {
    this.#backend = backend;
    this.#models = models;
    this.#tools = tools;
    this.recents = new ChatList(backend, PAGE_SIZE, (id) => {
      const chat = this.#chats.get(id);
      return (
        chat?.status === "replying" ||
        (chat?.status === "ready" && !chat.updatedAt)
      );
    });
    this.#lists.add(this.recents);
  }

  /** Keeps `list` up to date until the returned function is called. */
  track(list: ChatList): () => void {
    this.#lists.add(list);
    return () => this.#lists.delete(list);
  }

  /** Fetches the lists again, after changes may have been missed. */
  async refresh() {
    await Promise.all([...this.#lists].map((list) => list.refresh()));
    for (const { id, title, pinned } of this.recents.chats) {
      const open = this.#chats.get(id);
      if (open) Object.assign(open, { title, pinned });
    }
  }

  /** Shows a saved chat that is new or was changed, here or elsewhere. */
  changed({ id, title, updatedAt, pinned }: SavedChat) {
    const open = this.#chats.get(id);
    if (open) Object.assign(open, { title, updatedAt, pinned });
    for (const list of this.#lists)
      list.update({ id, title, updatedAt, pinned });
  }

  /** Drops a chat that was deleted, here or elsewhere. */
  deleted(id: string) {
    this.#chats.get(id)?.deleted();
    this.#chats.delete(id);
    for (const list of this.#lists) list.remove(id);
  }

  /** The chat `id`, loaded from the server the first time. */
  open(id: string): Chat {
    let chat = this.#chats.get(id);
    if (!chat || chat.status === "failed") {
      chat = this.#create(id);
      void chat.load();
    }
    return chat;
  }

  /** Starts a chat with the selected tools and its first message; returns its id. */
  start(message: string, attached: Attached = {}): string {
    const chat = this.#create(crypto.randomUUID());
    chat.mcpServers = this.#tools.selected();
    this.send(chat, message, attached);
    return chat.id;
  }

  /** Copies a shared chat into the user's chats with the selected tools. */
  async fork(shareId: string, turns: number): Promise<Chat> {
    const id = crypto.randomUUID();
    await this.#backend.forkSharedChat(
      shareId,
      id,
      turns,
      this.#tools.selected(),
    );
    const chat = this.#create(id);
    await chat.load();
    if (chat.status === "failed") throw new Error(chat.error);
    return chat;
  }

  /** Sends a message to the selected model. */
  send(chat: Chat, message: string, attached: Attached) {
    void chat.send(message, attached, this.#options(chat));
    this.#toTop(chat);
  }

  /** Asks the selected model for a new last reply. */
  retry(chat: Chat) {
    void chat.retry(this.#options(chat));
    this.#toTop(chat);
  }

  async rename(id: string, title: string) {
    this.#edited(id, await this.#backend.updateConversation(id, { title }));
  }

  async pin(id: string, pinned: boolean) {
    this.#edited(id, await this.#backend.updateConversation(id, { pinned }));
  }

  #edited(id: string, changes: { title?: string; pinned?: boolean }) {
    const open = this.#chats.get(id);
    if (open) Object.assign(open, changes);
    const chat = this.recents.chats.find((recent) => recent.id === id) ?? open;
    if (!chat) return;
    const { title, updatedAt, pinned } = chat;
    for (const list of this.#lists)
      list.update({ id, title, updatedAt, pinned, ...changes });
  }

  async delete(id: string) {
    this.#chats.get(id)?.stop();
    await this.#backend.deleteConversation(id);
    this.deleted(id);
  }

  #toTop({ id, title, pinned }: Chat) {
    const updatedAt = Math.floor(Date.now() / 1000);
    this.recents.update({ id, title, updatedAt, pinned });
  }

  async #options(chat: Chat) {
    const [options, mcpServers] = await Promise.all([
      this.#models.options(),
      this.#tools.usable(chat.mcpServers),
    ]);
    return { ...options, mcpServers };
  }

  #create(id: string): Chat {
    const chat = new Chat(this.#backend, id, (title) =>
      this.#edited(id, { title }),
    );
    this.#chats.set(id, chat);
    return chat;
  }
}
