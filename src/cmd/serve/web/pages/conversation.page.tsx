import { h } from "preact";
import { useEffect, useRef } from "preact/hooks";
import { Attachments } from "../libs/attachments.ts";
import {
  rx,
  useInject,
  useRouteParams,
  useRouter,
  useViewModel,
} from "../libs/rx.ts";
import {
  type Chat,
  ChatsService,
  type Turn,
} from "../services/chats.service.ts";
import { ModelsService } from "../services/models.service.ts";
import { ToolsService } from "../services/tools.service.ts";
import { Activity } from "../components/activity.tsx";
import { ChatMenu } from "../components/chat-menu.tsx";
import { Composer } from "../components/composer.tsx";
import { CopyButton } from "../components/copy-button.tsx";
import { FileChip } from "../components/file-chip.tsx";
import { Icon } from "../components/icon.tsx";
import { Markdown } from "../components/markdown.tsx";
import { ToolMenu } from "../components/tool-menu.tsx";
import { ModelMenu } from "../partials/model-menu.partial.tsx";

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

export class ConversationPageViewModel {
  @rx accessor draft = "";
  @rx accessor attachments = new Attachments();
  @rx accessor atEnd = true;
  @rx accessor chat: Chat;
  @rx accessor models: ModelsService;
  @rx accessor tools: ToolsService;
  #chats: ChatsService;

  constructor(
    chats: ChatsService,
    models: ModelsService,
    tools: ToolsService,
    id: string,
  ) {
    this.#chats = chats;
    this.models = models;
    this.tools = tools;
    this.chat = chats.open(id);
  }

  send() {
    this.#chats.send(this.chat, this.draft.trim(), this.attachments.take());
    this.draft = "";
    this.atEnd = true;
  }

  rename(title: string) {
    return this.#chats.rename(this.chat.id, title);
  }

  pin(pinned: boolean) {
    return this.#chats.pin(this.chat.id, pinned);
  }

  async delete() {
    await this.#chats.delete(this.chat.id);
    navigation.navigate("/", { history: "replace" });
  }

  retry() {
    this.#chats.retry(this.chat);
    this.atEnd = true;
  }
}

export function ConversationPage() {
  const vm = useViewModel(ConversationPageViewModel, [
    useInject(ChatsService),
    useInject(ModelsService),
    useInject(ToolsService),
    useRouteParams().id,
  ]);
  const router = useRouter();
  const { chat } = vm;
  const replying = chat.status === "replying";
  const end = useRef<HTMLDivElement>(null);
  const messages = useRef<HTMLDivElement>(null);

  // Stay at the end as the reply grows, unless the user has scrolled up.
  useEffect(() => {
    const resized = new ResizeObserver(() => {
      if (vm.atEnd) end.current?.scrollIntoView({ block: "end" });
    });
    resized.observe(messages.current!);
    resized.observe(messages.current!.parentElement!);

    const scrolled = new IntersectionObserver(([entry]) => {
      vm.atEnd = entry.isIntersecting;
    });
    scrolled.observe(end.current!);
    return () => {
      resized.disconnect();
      scrolled.disconnect();
    };
  }, []);

  return (
    <main className="conversation">
      <header className="conversation-header">
        <h1>{chat.title}</h1>
        <ChatMenu
          title={chat.title}
          pinned={chat.pinned}
          onPin={(pinned) => vm.pin(pinned)}
          onRename={(title) => vm.rename(title)}
          onDelete={() => vm.delete()}
        />
        <button className="conversation-share">
          <Icon name="share" />
          Share
        </button>
      </header>

      <div className="conversation-scroll">
        <div className="conversation-messages" ref={messages}>
          {chat.status === "failed" && (
            <p className="conversation-error" role="alert">
              Unable to open this chat: {chat.error}
            </p>
          )}
          {chat.turns.map((turn, i) => {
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
            const streaming = replying && i === chat.turns.length - 1;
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
                    {i === chat.turns.length - 1 && (
                      <button aria-label="Try again" onClick={() => vm.retry()}>
                        <Icon name="retry" size={14} />
                      </button>
                    )}
                  </div>
                )}
              </div>
            );
          })}
        </div>
        <div className="conversation-end" ref={end}></div>
      </div>

      <footer className="conversation-footer">
        {!vm.atEnd && (
          <button
            className="conversation-to-end"
            aria-label="Go to the latest message"
            onClick={() => {
              vm.atEnd = true;
              end.current?.scrollIntoView({ block: "end" });
            }}
          >
            <Icon name="arrowDown" />
          </button>
        )}
        <Composer
          compact
          placeholder="Reply"
          modelMenu={<ModelMenu />}
          toolMenu={
            vm.tools.loaded &&
            (chat.status === "ready" || replying) && (
              <ToolMenu
                tools={vm.tools.available}
                selected={chat.mcpServers}
                error={vm.tools.error}
                saveError={chat.toolsError}
                replying={replying}
                onToggle={(id) => chat.toggleTool(id)}
                onSetUp={() =>
                  navigation.navigate(
                    router.href({ overlay: "settings/tools" }),
                  )
                }
              />
            )
          }
          value={vm.draft}
          disabled={chat.status !== "ready" || vm.attachments.reading > 0}
          images={vm.attachments.images}
          files={vm.attachments.files}
          attachError={vm.attachments.error}
          readsImages={vm.models.readsImages}
          onAttach={(files) => vm.attachments.add(files)}
          onRemoveImage={(i) => vm.attachments.removeImage(i)}
          onRemoveFile={(i) => vm.attachments.removeFile(i)}
          onInput={(value) => (vm.draft = value)}
          onSend={() => vm.send()}
          onStop={replying ? () => chat.stop() : undefined}
        />
      </footer>
    </main>
  );
}
