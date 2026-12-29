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
import { type Chat, ChatsService } from "../services/chats.service.ts";
import { ModelsService } from "../services/models.service.ts";
import { ToolsService } from "../services/tools.service.ts";
import { ChatMenu } from "../components/chat-menu.tsx";
import { Composer } from "../components/composer.tsx";
import { Icon } from "../components/icon.tsx";
import { Messages } from "../components/messages.tsx";
import { ToolMenu } from "../components/tool-menu.tsx";
import { ModelMenu } from "../partials/model-menu.partial.tsx";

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
          onShare={() =>
            navigation.navigate(
              router.href({ overlay: `share/${encodeURIComponent(chat.id)}` }),
            )
          }
        />
        <button
          className="conversation-share"
          onClick={() =>
            navigation.navigate(
              router.href({ overlay: `share/${encodeURIComponent(chat.id)}` }),
            )
          }
        >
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
          <Messages
            turns={chat.turns}
            replying={replying}
            onRetry={() => vm.retry()}
          />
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
