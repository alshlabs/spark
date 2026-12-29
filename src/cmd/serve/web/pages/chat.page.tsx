import { h } from "preact";
import { useEffect, useRef } from "preact/hooks";
import { Attachments, pastedFiles } from "../libs/attachments.ts";
import { rx, subscribe, useInject, useViewModel } from "../libs/rx.ts";
import {
  BackendService,
  HttpError,
  type ChatEvent,
  type SavedChat,
  type TextFile,
} from "../services/backend.service.ts";
import {
  EmbedService,
  type Model,
  type Settings,
} from "../services/embed.service.ts";
import { FileChip } from "../components/file-chip.tsx";
import { Icon } from "../components/icon.tsx";
import { Markdown } from "../components/markdown.tsx";
import { ToolItem, type ToolStep } from "../components/tool-item.tsx";

type TextStep = { type: "text"; text: string };
type Reply = { items: Array<TextStep | ToolStep>; error: string | null };
type Turn =
  | { role: "user"; text: string; images?: string[]; files?: TextFile[] }
  | { role: "assistant"; turn: Reply };
type History =
  | { state: "loading" }
  | { state: "ok"; chats: SavedChat[] }
  | { state: "error"; error: string };
type Me =
  | { state: "checking" }
  | { state: "ok"; email: string; created: boolean }
  | { state: "signedOut" }
  | { state: "error"; error: string };

const errorMessage = (err: unknown) =>
  err instanceof Error ? err.message : String(err);
const isAbort = (err: unknown) =>
  err instanceof Error && err.name === "AbortError";

function ago(unixSeconds: number): string {
  const minutes = Math.floor((Date.now() / 1000 - unixSeconds) / 60);
  if (minutes < 1) return "Just now";
  if (minutes < 60) return minutes + " min ago";
  if (minutes < 24 * 60) return Math.floor(minutes / 60) + " h ago";
  if (minutes < 48 * 60) return "Yesterday";
  if (minutes < 7 * 24 * 60) return Math.floor(minutes / 1440) + " days ago";
  return new Date(unixSeconds * 1000).toLocaleDateString();
}

export class ChatPageViewModel {
  @rx accessor me: Me = { state: "checking" };
  @rx accessor busy = false;
  @rx accessor draft = "";
  @rx accessor attachments = new Attachments();
  @rx accessor imageModels: string[] = [];
  @rx accessor turns: Turn[] = [];
  @rx accessor historyOpen = false;
  @rx accessor history: History = { state: "loading" };
  // Ask: host tools marked `confirm` wait for Allow/Deny. Auto: they run
  // without asking (the user's choice overrides the host page's).
  @rx accessor approval: "ask" | "auto" = "ask";
  @rx accessor settings: Settings;
  @rx accessor modelId: string;
  // The level the user (or host) chose; what is sent depends on the model (levelFor).
  @rx accessor chosenLevel: string;

  /** Keep the view pinned to the bottom while streaming, unless the user scrolled up. */
  stick = true;
  input: HTMLTextAreaElement | null = null;
  @rx accessor conversation: string = crypto.randomUUID();
  #abort: AbortController | null = null;
  /** Who was last signed in; kept while signed out. */
  #email = "";
  #checking = false;
  #signOuts = 0;
  /** Counts chats opened or started, to drop a late answer for an older one. */
  #opens = 0;
  #unsubscribe: Array<() => void> = [];
  readonly #embed: EmbedService;
  readonly #backend: BackendService;

  constructor(embed: EmbedService, backend: BackendService) {
    this.#embed = embed;
    this.#backend = backend;
    this.settings = embed.settings;
    this.modelId = embed.settings.defaultModel;
    this.chosenLevel = embed.settings.defaultReasoningLevel;
    // Not in onInit, which can run after a host's newChat() that follows start().
    this.#unsubscribe.push(
      embed.onHostCommand("newChat", () => this.newChat()),
    );
  }

  get model(): Model | undefined {
    const models = this.settings.models;
    return models.find((m) => m.id === this.modelId) || models[0];
  }

  get level(): string | undefined {
    return this.#embed.levelFor(this.model, this.chosenLevel);
  }

  get signedIn(): boolean {
    return this.me.state === "ok";
  }

  get readsImages(): boolean {
    const model = this.model;
    return !!model && this.imageModels.includes(model.modelID);
  }

  get unreadable(): boolean {
    return this.attachments.images.length > 0 && !this.readsImages;
  }

  get canSend(): boolean {
    return (
      this.ready &&
      !this.busy &&
      this.draft.trim() !== "" &&
      this.attachments.reading === 0 &&
      !this.unreadable
    );
  }

  get ready(): boolean {
    return this.signedIn && this.model !== undefined;
  }

  onInit() {
    const embed = this.#embed;
    this.#unsubscribe.push(
      subscribe(embed, "settings", () => {
        const next = embed.settings;
        this.settings = next;
        if (!next.models.some((m) => m.id === this.modelId))
          this.modelId = next.defaultModel;
      }),
      embed.onHostCommand("setModel", (id) => (this.modelId = id)),
      embed.onHostCommand("setReasoningLevel", (l) => (this.chosenLevel = l)),
    );
    // The user can sign in or out, or as someone else, in another tab: look
    // again when they come back.
    const recheck = () => {
      if (document.visibilityState === "visible") void this.#checkSession();
    };
    document.addEventListener("visibilitychange", recheck);
    window.addEventListener("focus", recheck);
    this.#unsubscribe.push(() => {
      document.removeEventListener("visibilitychange", recheck);
      window.removeEventListener("focus", recheck);
    });
    void this.#checkSession();
  }

  onDestroy() {
    for (const fn of this.#unsubscribe.splice(0)) fn();
    this.#abort?.abort();
  }

  async #checkSession() {
    if (this.#checking) return;
    this.#checking = true;
    // An answer that another call's 401 overtook says nothing about now.
    const signOuts = this.#signOuts;
    try {
      const { email, key_created, imageModels } =
        await this.#backend.identity();
      if (signOuts !== this.#signOuts) return;
      // Nothing new: the host has heard it, and `created` stays on show.
      if (this.me.state === "ok" && email === this.#email) return;
      const first = !this.#email;
      if (!first && this.#email !== email) this.#forgetUser();
      this.#email = email;
      this.approval =
        localStorage.getItem(this.#storageKey("approval")) === "auto"
          ? "auto"
          : "ask";
      const saved = sessionStorage.getItem(this.#storageKey("chat"));
      if (first && saved && this.#opens === 0) {
        // Before `me` is set, so that nothing can be sent until it has loaded.
        await this.openChat(saved);
        if (signOuts !== this.#signOuts) return;
      } else this.#saveChat();
      this.imageModels = imageModels;
      this.me = { state: "ok", email, created: !!key_created };
      this.#embed.notifyHost("signedIn", { email });
    } catch (err) {
      if (this.#sessionEnded(err) || signOuts !== this.#signOuts) return;
      // A blip mustn't hide the chat of someone already signed in.
      if (this.me.state === "ok") return;
      const error = errorMessage(err);
      if (this.me.state !== "error" || this.me.error !== error)
        this.#embed.notifyHost("signedOut", { reason: error });
      this.me = { state: "error", error };
    } finally {
      this.#checking = false;
    }
  }

  /** Shows the sign-in button if `err` says that there is no session. */
  #sessionEnded(err: unknown): boolean {
    if (!(err instanceof HttpError) || err.status !== 401) return false;
    if (this.me.state !== "signedOut") {
      this.#signOuts++;
      this.me = { state: "signedOut" };
      this.historyOpen = false;
      // Not the response body: a proxy's is a whole HTML page.
      this.#embed.notifyHost("signedOut", { reason: "not signed in" });
    }
    return true;
  }

  /** Leaves nothing of the previous user's: someone else signed in. */
  #forgetUser() {
    this.newChat();
    this.draft = "";
    this.attachments = new Attachments();
    this.history = { state: "loading" };
  }

  // Neither a history key nor an email contains a space.
  #storageKey(name: "chat" | "approval"): string {
    return `spark-${name} ${this.#backend.historyKey} ${this.#email}`;
  }

  /** Remembers the open chat, so that it is still open after a page refresh. */
  #saveChat() {
    if (!this.#email) return;
    const key = this.#storageKey("chat");
    if (this.turns.length) sessionStorage.setItem(key, this.conversation);
    else sessionStorage.removeItem(key);
  }

  #refresh() {
    this.turns = [...this.turns];
  }

  newChat() {
    this.#opens++;
    this.#abort?.abort();
    this.historyOpen = false;
    this.turns = [];
    this.conversation = crypto.randomUUID();
    this.#saveChat();
    this.input?.focus();
  }

  toggleHistory() {
    this.historyOpen = !this.historyOpen;
    if (this.historyOpen) void this.#loadHistory();
  }

  // The calls below drop an answer that is meant for a previous user.

  async #loadHistory() {
    const email = this.#email;
    this.history = { state: "loading" };
    try {
      const chats = await this.#backend.conversations();
      if (email === this.#email) this.history = { state: "ok", chats };
    } catch (err) {
      if (!this.#sessionEnded(err) && email === this.#email)
        this.history = { state: "error", error: errorMessage(err) };
    }
  }

  async openChat(id: string) {
    const open = ++this.#opens;
    this.#abort?.abort();
    const email = this.#email;
    try {
      const chat = await this.#backend.conversation(id);
      if (email !== this.#email || open !== this.#opens) return;
      this.turns = chat.turns.map((t) =>
        t.role === "user"
          ? t
          : {
              role: "assistant",
              turn: {
                items: t.items.map((it) =>
                  it.type === "tool" && it.result === null
                    ? { ...it, result: "error: no result" }
                    : it,
                ),
                error: null,
              },
            },
      );
      this.conversation = id;
      this.#saveChat();
      this.historyOpen = false;
      this.stick = true;
      this.input?.focus();
    } catch (err) {
      if (!this.#sessionEnded(err) && email === this.#email)
        this.history = { state: "error", error: errorMessage(err) };
    }
  }

  async deleteChat(id: string) {
    const email = this.#email;
    try {
      await this.#backend.deleteConversation(id);
    } catch (err) {
      if (!this.#sessionEnded(err) && email === this.#email)
        this.history = { state: "error", error: errorMessage(err) };
      return;
    }
    if (this.history.state === "ok")
      this.history = {
        state: "ok",
        chats: this.history.chats.filter((c) => c.id !== id),
      };
    if (id === this.conversation) {
      this.#abort?.abort();
      this.turns = [];
      this.conversation = crypto.randomUUID();
      this.#saveChat();
    }
  }

  stop() {
    this.#abort?.abort();
  }

  toggleApproval() {
    this.approval = this.approval === "ask" ? "auto" : "ask";
    localStorage.setItem(this.#storageKey("approval"), this.approval);
  }

  onKey(e: KeyboardEvent) {
    if (e.key === "Enter" && !e.shiftKey && !e.isComposing) {
      e.preventDefault();
      void this.send();
    }
  }

  async send() {
    const message = this.draft.trim();
    const model = this.model;
    if (!this.canSend || !model) return;
    this.draft = "";
    const attached = this.attachments.take();
    const turn: Reply = { items: [], error: null };
    this.turns = [
      ...this.turns,
      { role: "user", text: message, ...attached },
      { role: "assistant", turn },
    ];
    this.#saveChat();
    this.stick = true;
    this.busy = true;
    const ctrl = new AbortController();
    this.#abort = ctrl;
    const toolsById = new Map<string, ToolStep>();
    const tools = this.#embed.toolsFor(model);
    const toolDefs = new Map(tools.map((t) => [t.name, t]));
    const session = this.conversation;

    // A tool the host page runs: ask the user first if it needs confirmation
    // and they haven't chosen Auto, run it in the host, then hand the result
    // to the waiting turn.
    const runClientTool = async (item: ToolStep) => {
      let result: string | undefined;
      if (toolDefs.get(item.name)?.confirm && this.approval === "ask") {
        item.confirm = "pending";
        this.#refresh();
        const allowed = await new Promise<boolean>(
          (resolve) => (item.decide = resolve),
        );
        item.confirm = allowed ? "allowed" : "denied";
        item.decide = null;
        if (!allowed) result = "error: the user declined this tool call";
      }
      if (result === undefined && !ctrl.signal.aborted) {
        let args: unknown;
        try {
          args = JSON.parse(item.args || "{}");
        } catch {
          args = null;
        }
        if (!args || typeof args !== "object" || Array.isArray(args))
          result = "error: the arguments are not a JSON object";
        else {
          const onAbort = () => this.#embed.cancelHostTool(item.id);
          ctrl.signal.addEventListener("abort", onAbort, { once: true });
          result = await this.#embed.callHostTool(item.id, item.name, args);
          ctrl.signal.removeEventListener("abort", onAbort);
        }
      }
      if (ctrl.signal.aborted) return;
      item.result = result || "";
      this.#refresh();
      try {
        await this.#backend.sendToolResult(
          session,
          item.id,
          item.result,
          ctrl.signal,
        );
      } catch (err) {
        // Otherwise the turn reports its own failure. Without a session the
        // result can never arrive, so don't leave the turn waiting for it.
        if (this.#sessionEnded(err)) ctrl.abort();
      }
    };
    ctrl.signal.addEventListener("abort", () => {
      for (const it of turn.items)
        if (it.type === "tool" && it.decide) it.decide(false);
    });

    const apply = (ev: ChatEvent) => {
      const last = turn.items[turn.items.length - 1];
      if (ev.type === "delta") {
        if (last && last.type === "text") last.text += ev.text;
        else turn.items.push({ type: "text", text: ev.text });
      } else if (ev.type === "tool_call" || ev.type === "client_tool_call") {
        const item: ToolStep = {
          type: "tool",
          id: ev.id ?? "",
          name: ev.name,
          args: ev.arguments ?? "",
          result: null,
          client: ev.type === "client_tool_call",
        };
        toolsById.set(item.id, item);
        turn.items.push(item);
        if (item.client) void runClientTool(item);
      } else if (ev.type === "tool_result") {
        const item = toolsById.get(ev.id ?? "");
        if (item) item.result = ev.text ?? "";
      } else if (ev.type === "error") {
        turn.error = ev.text;
      }
    };

    const level = this.level;
    try {
      const events = this.#backend.chat(
        {
          conversation: session,
          message,
          model: model.modelID,
          systemPrompt: model.systemPrompt || undefined,
          reasoningLevel: level,
          temperature: model.temperature,
          top_p: model.top_p,
          images: attached.images.length ? attached.images : undefined,
          files: attached.files.length ? attached.files : undefined,
          mcpServers: this.settings.mcpServers.length
            ? this.settings.mcpServers
            : undefined,
          tools: tools.length
            ? tools.map(({ name, description, inputSchema }) => ({
                name,
                description,
                inputSchema,
              }))
            : undefined,
        },
        ctrl.signal,
      );
      for await (const ev of events) {
        apply(ev);
        if (ev.type === "error")
          this.#embed.notifyHost("error", { message: ev.text });
        this.#refresh();
      }
    } catch (err) {
      if (this.#sessionEnded(err)) {
        // The message was refused: give it back, ahead of anything typed since.
        if (session === this.conversation) {
          this.turns = this.turns.slice(0, -2);
          this.draft = [message, this.draft].filter(Boolean).join("\n\n");
          this.attachments.images = attached.images;
          this.attachments.files = attached.files;
        }
      } else {
        turn.error = isAbort(err) ? "Stopped." : errorMessage(err);
        if (!isAbort(err))
          this.#embed.notifyHost("error", { message: errorMessage(err) });
      }
    } finally {
      // Mark tools that never got a result (stopped mid-call).
      for (const it of turn.items)
        if (it.type === "tool" && it.result === null)
          it.result = "error: no result";
      this.#abort = null;
      this.busy = false;
      this.#refresh();
      this.input?.focus();
    }
  }
}

function ReplyTimeline({ turn, busy }: { turn: Reply; busy: boolean }) {
  const last = turn.items[turn.items.length - 1];
  const pondering =
    busy && (!last || (last.type === "tool" && last.result !== null));
  return (
    <ul className="timeline">
      {turn.items.map((it) =>
        it.type === "text" ? (
          <li className="step text">
            <Markdown text={it.text} streaming={busy && it === last} />
          </li>
        ) : (
          <ToolItem item={it} />
        ),
      )}
      {pondering && (
        <li className="step pondering">
          <span>Pondering…</span>
        </li>
      )}
      {turn.error && (
        <li className="step failed">
          <span className="error">{turn.error}</span>
        </li>
      )}
    </ul>
  );
}

const capitalize = (l: string) => l.charAt(0).toUpperCase() + l.slice(1);

export function ChatPage() {
  const embed = useInject(EmbedService);
  const backend = useInject(BackendService);
  const vm = useViewModel(ChatPageViewModel, [embed, backend]);
  const scroller = useRef<HTMLElement>(null);
  const picker = useRef<HTMLInputElement>(null);
  const { me, busy, draft, turns, settings, model, level, ready } = vm;
  const { attachments } = vm;
  const attachError = vm.unreadable
    ? "This model can't read images. Remove them or choose another model."
    : attachments.error;

  const stickToEnd = () => {
    const el = scroller.current;
    if (el && vm.stick) el.scrollTop = el.scrollHeight;
  };
  useEffect(stickToEnd);

  // Grow the textarea with its content.
  useEffect(() => {
    const ta = vm.input;
    if (!ta) return;
    ta.style.height = "auto";
    ta.style.height = Math.min(ta.scrollHeight, 200) + "px";
  }, [draft]);

  const lastTop = useRef(0);
  const onScroll = () => {
    const el = scroller.current;
    if (!el) return;
    // Only moving up lets go of the end: a diagram drawn late also adds height.
    if (el.scrollHeight - el.scrollTop - el.clientHeight < 40) vm.stick = true;
    else if (el.scrollTop < lastTop.current) vm.stick = false;
    lastTop.current = el.scrollTop;
  };

  const placeholder = busy
    ? "Waiting for the reply…"
    : me.state === "checking"
      ? "Connecting…"
      : me.state === "signedOut"
        ? "Sign in to use the chat"
        : me.state === "error"
          ? "The chat isn't available"
          : !model
            ? "No model configured by the host page"
            : `Message ${embed.name}…`;

  return (
    <div
      className="panel"
      onKeyDown={(e) => {
        if (e.key === "Escape") vm.historyOpen = false;
      }}
    >
      <header className="bar">
        <div className="tab">
          <span className="mark"></span>
          {embed.name}
        </div>
        <div className="bar-right">
          <button
            className={"icon" + (vm.historyOpen ? " active" : "")}
            title="Chat history"
            aria-expanded={vm.historyOpen}
            disabled={me.state === "signedOut"}
            onClick={() => vm.toggleHistory()}
          >
            <svg
              viewBox="0 0 24 24"
              width="18"
              height="18"
              fill="none"
              stroke="currentColor"
              stroke-width="1.8"
              stroke-linecap="round"
              stroke-linejoin="round"
            >
              <circle cx="12" cy="12" r="9" />
              <path d="M12 7v5l3 2" />
            </svg>
          </button>
          <button
            className="icon"
            title="New chat"
            onClick={() => vm.newChat()}
          >
            +
          </button>
        </div>
      </header>

      {vm.historyOpen && (
        <div
          className="history-backdrop"
          onClick={() => (vm.historyOpen = false)}
        >
          <div className="history" onClick={(e) => e.stopPropagation()}>
            <div className="history-title">Recent chats</div>
            {vm.history.state === "loading" && (
              <div className="history-empty">Loading…</div>
            )}
            {vm.history.state === "error" && (
              <div className="history-empty error">{vm.history.error}</div>
            )}
            {vm.history.state === "ok" && vm.history.chats.length === 0 && (
              <div className="history-empty">No saved chats yet.</div>
            )}
            {vm.history.state === "ok" &&
              vm.history.chats.map((c) => (
                <div
                  className={
                    "history-item" +
                    (c.id === vm.conversation ? " current" : "")
                  }
                  onClick={() => void vm.openChat(c.id)}
                >
                  <span className="history-name">{c.title}</span>
                  <span className="history-time">{ago(c.updatedAt)}</span>
                  <button
                    className="history-delete"
                    title="Delete chat"
                    onClick={(e) => {
                      e.stopPropagation();
                      void vm.deleteChat(c.id);
                    }}
                  >
                    <svg
                      viewBox="0 0 24 24"
                      width="14"
                      height="14"
                      fill="none"
                      stroke="currentColor"
                      stroke-width="1.8"
                      stroke-linecap="round"
                      stroke-linejoin="round"
                    >
                      <path d="M4 7h16M10 11v6M14 11v6M6 7l1 13h10l1-13M9 7V4h6v3" />
                    </svg>
                  </button>
                </div>
              ))}
          </div>
        </div>
      )}

      <main
        className="scroll"
        ref={scroller}
        onScroll={onScroll}
        onLoadCapture={stickToEnd} // a diagram was drawn
      >
        {me.state === "signedOut" && (
          <div className="sign-in">
            <p>Sign in to use the chat</p>
            {/* Opened right in the click, or popup blockers stop it. */}
            <button onClick={() => window.open("./signed-in.html")}>
              Sign in
            </button>
          </div>
        )}
        {me.state === "error" && (
          <div className="notice">Not signed in: {me.error}</div>
        )}
        {vm.signedIn && !model && (
          <div className="notice">No model configured by the host page</div>
        )}
        {me.state === "ok" && me.created && turns.length === 0 && (
          <div className="notice soft">A Bifrost key was created for you.</div>
        )}
        {turns.length === 0 && ready && (
          <div className="empty">Ask anything. Web search is available.</div>
        )}
        {/* Hidden until it is known who is looking. */}
        {vm.signedIn &&
          turns.map((t, i) =>
            t.role === "user" ? (
              <div className="user-msg">
                {t.images?.map((image, n) => (
                  <img src={image} alt={`Attached image ${n + 1}`} />
                ))}
                {t.files?.map((file) => (
                  <FileChip name={file.name} />
                ))}
                <div>{t.text}</div>
              </div>
            ) : (
              <ReplyTimeline
                turn={t.turn}
                busy={busy && i === turns.length - 1}
              />
            ),
          )}
      </main>

      <footer className="composer-wrap">
        <div className={"composer" + (ready ? "" : " disabled")}>
          {attachments.images.length + attachments.files.length > 0 && (
            <div className="composer-attachments">
              {attachments.images.map((image, i) => (
                <div className="composer-image">
                  <img src={image} alt={`Attached image ${i + 1}`} />
                  <button
                    aria-label={`Remove image ${i + 1}`}
                    onClick={() => attachments.removeImage(i)}
                  >
                    <Icon name="close" size={10} />
                  </button>
                </div>
              ))}
              {attachments.files.map((file, i) => (
                <FileChip
                  name={file.name}
                  onRemove={() => attachments.removeFile(i)}
                />
              ))}
            </div>
          )}
          {attachError && (
            <p className="composer-error" role="alert">
              {attachError}
            </p>
          )}
          <textarea
            ref={(el) => {
              vm.input = el;
            }}
            rows={1}
            placeholder={placeholder}
            value={draft}
            disabled={!ready}
            onInput={(e) => (vm.draft = e.currentTarget.value)}
            onKeyDown={(e) => vm.onKey(e)}
            onPaste={(e) => {
              if (busy) return;
              const files = pastedFiles(e, vm.readsImages);
              if (files.length === 0) return;
              e.preventDefault();
              void attachments.add(files);
            }}
          ></textarea>
          <div className="composer-row">
            <input
              ref={picker}
              type="file"
              multiple
              hidden
              onChange={(e) => {
                void attachments.add([...(e.currentTarget.files ?? [])]);
                e.currentTarget.value = ""; // so the same file can be picked again
              }}
            />
            <button
              className="icon attach"
              aria-label="Attach files"
              title={
                vm.readsImages
                  ? "Attach images or text files"
                  : "Attach text files"
              }
              disabled={!ready || busy}
              onClick={() => picker.current?.click()}
            >
              <svg
                viewBox="0 0 24 24"
                width="18"
                height="18"
                fill="none"
                stroke="currentColor"
                stroke-width="1.8"
                stroke-linecap="round"
              >
                <path d="M12 5v14M5 12h14" />
              </svg>
            </button>
            {settings.showModelPicker && settings.models.length > 0 && (
              <select
                className="model-picker"
                title="Model"
                value={model ? model.id : ""}
                disabled={busy}
                onChange={(e) => (vm.modelId = e.currentTarget.value)}
              >
                {settings.models.map((m) => (
                  <option value={m.id}>{m.displayName}</option>
                ))}
              </select>
            )}
            {settings.showReasoningLevelPicker && model && level && (
              <select
                className="model-picker"
                title="Reasoning level"
                value={level}
                disabled={busy}
                onChange={(e) => (vm.chosenLevel = e.currentTarget.value)}
              >
                {model.reasoningLevels.map((l) => (
                  <option value={l}>{capitalize(l)}</option>
                ))}
              </select>
            )}
            <span className="spacer"></span>
            <button
              className="approval"
              title={
                vm.approval === "ask"
                  ? "Ask before running tools (click for Auto)"
                  : "Run tools without asking (click for Ask)"
              }
              disabled={!vm.signedIn}
              onClick={() => vm.toggleApproval()}
            >
              <svg
                viewBox="0 0 24 24"
                width="15"
                height="15"
                fill="none"
                stroke="currentColor"
                stroke-width="1.8"
                stroke-linecap="round"
                stroke-linejoin="round"
              >
                {vm.approval === "ask" ? (
                  <path d="M20 13c0 5-3.5 7.5-7.66 8.95a1 1 0 0 1-.67-.01C7.5 20.5 4 18 4 13V6a1 1 0 0 1 1-1c2 0 4.5-1.2 6.24-2.72a1.17 1.17 0 0 1 1.52 0C14.51 3.81 17 5 19 5a1 1 0 0 1 1 1z" />
                ) : (
                  <path d="M4 14a1 1 0 0 1-.78-1.63l9.9-10.2a.5.5 0 0 1 .86.46l-1.92 6.02A1 1 0 0 0 13 10h7a1 1 0 0 1 .78 1.63l-9.9 10.2a.5.5 0 0 1-.86-.46l1.92-6.02A1 1 0 0 0 11 14z" />
                )}
              </svg>
              {vm.approval === "ask" ? "Ask" : "Auto"}
            </button>
            {busy ? (
              <button
                className="send stop"
                title="Stop"
                onClick={() => vm.stop()}
              >
                <span className="sq"></span>
              </button>
            ) : (
              <button
                className="send"
                title="Send (Enter)"
                disabled={!vm.canSend}
                onClick={() => void vm.send()}
              >
                ↑
              </button>
            )}
          </div>
        </div>
      </footer>
    </div>
  );
}
