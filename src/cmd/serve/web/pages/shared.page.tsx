import { h } from "preact";
import { Attachments } from "../libs/attachments.ts";
import { rx, useInject, useRouteParams, useViewModel } from "../libs/rx.ts";
import {
  BackendService,
  HttpError,
  type SavedTurn,
} from "../services/backend.service.ts";
import { ChatsService } from "../services/chats.service.ts";
import { ModelsService } from "../services/models.service.ts";
import { ToolsService } from "../services/tools.service.ts";
import { Composer } from "../components/composer.tsx";
import { Messages } from "../components/messages.tsx";
import { ModelMenu } from "../partials/model-menu.partial.tsx";

const errorMessage = (err: unknown) =>
  err instanceof HttpError && err.status === 404
    ? "this link doesn't work any more"
    : err instanceof Error
      ? err.message
      : String(err);

export class SharedPageViewModel {
  @rx accessor title = "";
  @rx accessor turns: SavedTurn[] = [];
  @rx accessor loading = true;
  @rx accessor error = "";
  @rx accessor draft = "";
  @rx accessor attachments = new Attachments();
  @rx accessor forking = false;
  @rx accessor sendError = "";
  @rx accessor models: ModelsService;
  @rx accessor tools: ToolsService;
  shareId: string;
  #backend: BackendService;
  #chats: ChatsService;
  #destroyed = false;

  constructor(
    backend: BackendService,
    chats: ChatsService,
    models: ModelsService,
    tools: ToolsService,
    shareId: string,
  ) {
    this.#backend = backend;
    this.#chats = chats;
    this.models = models;
    this.tools = tools;
    this.shareId = shareId;
  }

  onInit() {
    void this.#load();
  }

  onDestroy() {
    this.#destroyed = true;
  }

  async #load() {
    try {
      const shared = await this.#backend.sharedChat(this.shareId);
      this.title = shared.title;
      this.turns = shared.turns;
    } catch (err) {
      this.error = errorMessage(err);
    } finally {
      this.loading = false;
    }
  }

  get ready(): boolean {
    return (
      !this.loading &&
      !this.error &&
      this.tools.loaded &&
      this.attachments.reading === 0 &&
      !this.forking
    );
  }

  async send() {
    const message = this.draft.trim();
    if (!message || !this.ready) return;
    const userTurns = this.turns.filter((turn) => turn.role === "user").length;
    this.forking = true;
    this.sendError = "";
    try {
      const chat = await this.#chats.fork(this.shareId, userTurns);
      this.draft = "";
      this.#chats.send(chat, message, this.attachments.take());
      if (!this.#destroyed) navigation.navigate("/chats/" + chat.id);
    } catch (err) {
      this.sendError = errorMessage(err);
    } finally {
      this.forking = false;
    }
  }
}

export function SharedPage() {
  const vm = useViewModel(SharedPageViewModel, [
    useInject(BackendService),
    useInject(ChatsService),
    useInject(ModelsService),
    useInject(ToolsService),
    useRouteParams().shareId,
  ]);

  return (
    <main className="conversation">
      <header className="conversation-header">
        <h1>{vm.title}</h1>
        <p className="shared-note">
          Shared chat. Send a message to continue in your own copy.
        </p>
      </header>

      <div className="conversation-scroll">
        <div className="conversation-messages">
          {vm.loading && <p role="status">Loading…</p>}
          {vm.error && (
            <p className="conversation-error" role="alert">
              Unable to open this chat: {vm.error}
            </p>
          )}
          <Messages turns={vm.turns} replying={false} />
        </div>
      </div>

      <footer className="conversation-footer">
        {vm.sendError && (
          <p className="conversation-error" role="alert">
            {vm.sendError}
          </p>
        )}
        <Composer
          compact
          placeholder="Reply"
          modelMenu={<ModelMenu />}
          value={vm.draft}
          disabled={!vm.ready}
          images={vm.attachments.images}
          files={vm.attachments.files}
          attachError={vm.attachments.error}
          readsImages={vm.models.readsImages}
          onAttach={(files) => vm.attachments.add(files)}
          onRemoveImage={(i) => vm.attachments.removeImage(i)}
          onRemoveFile={(i) => vm.attachments.removeFile(i)}
          onInput={(value) => (vm.draft = value)}
          onSend={() => vm.send()}
        />
      </footer>
    </main>
  );
}
