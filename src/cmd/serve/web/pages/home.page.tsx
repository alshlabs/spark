import { h } from "preact";
import { Attachments, pastedFiles } from "../libs/attachments.ts";
import { rx, useInject, useRouter, useViewModel } from "../libs/rx.ts";
import { ChatsService } from "../services/chats.service.ts";
import { ModelsService } from "../services/models.service.ts";
import { isReady, ToolsService } from "../services/tools.service.ts";
import { UserService } from "../services/user.service.ts";
import { Composer } from "../components/composer.tsx";
import { ToolPills } from "../components/tool-pills.tsx";
import { ModelMenu } from "../partials/model-menu.partial.tsx";

const GREETINGS = [
  "Warm wishes",
  "Welcome back",
  "Good to see you",
  "Hello there",
  "Ready when you are",
  "Let's get started",
  "Nice to see you",
  "Great to have you here",
];

const MODIFIER = /Mac|iP/.test(navigator.platform) ? "Cmd" : "Ctrl";

export class HomePageViewModel {
  @rx accessor draft = "";
  @rx accessor attachments = new Attachments();
  @rx accessor user: UserService;
  @rx accessor models: ModelsService;
  @rx accessor tools: ToolsService;
  #greeting = GREETINGS[Math.floor(Math.random() * GREETINGS.length)];

  #chats: ChatsService;

  constructor(
    user: UserService,
    models: ModelsService,
    tools: ToolsService,
    chats: ChatsService,
  ) {
    this.#chats = chats;
    this.user = user;
    this.models = models;
    this.tools = tools;
  }

  onInit() {
    document.addEventListener("paste", this.#onPaste);
  }

  onDestroy() {
    document.removeEventListener("paste", this.#onPaste);
  }

  /** Attaches files pasted anywhere on the page; the composer handles its own. */
  #onPaste = (e: ClipboardEvent) => {
    if ((e.target as Element).closest?.("input, textarea")) return;
    if (document.querySelector("dialog[open]")) return; // an overlay is on top
    const files = pastedFiles(e, this.models.readsImages);
    if (files.length === 0) return;
    e.preventDefault();
    void this.attachments.add(files);
  };

  get greeting(): string {
    const { firstName } = this.user;
    return firstName ? `${this.#greeting}, ${firstName}` : this.#greeting;
  }

  send() {
    const id = this.#chats.start(this.draft.trim(), this.attachments.take());
    navigation.navigate("/chats/" + id);
  }
}

export function HomePage() {
  const vm = useViewModel(HomePageViewModel, [
    useInject(UserService),
    useInject(ModelsService),
    useInject(ToolsService),
    useInject(ChatsService),
  ]);

  const router = useRouter();
  const setUp = () =>
    navigation.navigate(router.href({ overlay: "settings/tools" }));

  // Everything appears at once, so nothing moves as the lists arrive.
  if (!vm.user.loaded || !vm.models.loaded || !vm.tools.loaded)
    return <main className="home-main"></main>;

  return (
    <main className="home-main">
      <a className="home-hint" href={router.href({ overlay: "search" })}>
        Command palette <kbd>{MODIFIER} + Shift + P</kbd>
      </a>
      <h1 className="home-greeting">{vm.greeting}</h1>
      <Composer
        placeholder="How can I help you today?"
        modelMenu={<ModelMenu />}
        value={vm.draft}
        disabled={vm.attachments.reading > 0}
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
      {vm.tools.error && (
        <p className="home-error" role="alert">
          Unable to load the tools: {vm.tools.error}
        </p>
      )}
      <ToolPills
        tools={vm.tools.available}
        onToggle={(tool) =>
          isReady(tool) ? vm.tools.toggle(tool.server) : setUp()
        }
        onSetUp={setUp}
      />
    </main>
  );
}
