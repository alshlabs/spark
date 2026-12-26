import { h } from "preact";
import { useEffect, useRef } from "preact/hooks";
import { Icon } from "../components/icon.tsx";
import {
  PreactRouter,
  rx,
  useInject,
  useRouter,
  useViewModel,
} from "../libs/rx.ts";
import { BackendService, type SavedChat } from "../services/backend.service.ts";
import { ChatsService } from "../services/chats.service.ts";

const MAX_ITEMS = 8;
/** How long typing must pause before a search, in milliseconds. */
const SEARCH_DELAY = 150;

/** Each opens a page (`href`) or an overlay over the current one. */
const COMMANDS: Array<
  { name: string; description: string } & (
    { href: string } | { overlay: string }
  )
> = [
  { name: "/new", description: "Start a new chat", href: "/" },
  { name: "/chats", description: "Show all chats", href: "/chats" },
  { name: "/settings", description: "Open settings", overlay: "settings" },
  {
    name: "/account",
    description: "Open account settings",
    overlay: "settings/account",
  },
  { name: "/usage", description: "Show usage", overlay: "settings/usage" },
  { name: "/tools", description: "Manage tools", overlay: "settings/tools" },
];

/** Opens `href`, or starts a chat with `prompt`. */
type Item = { title: string; description?: string } & (
  { href: string; prompt?: undefined } | { href?: undefined; prompt: string }
);

export class SearchViewModel {
  @rx accessor query = "";
  /** The chats found, or null when there was no search. */
  @rx accessor chats: SavedChat[] | null = null;
  @rx accessor searching = false;
  @rx accessor error = "";
  /** Index of the item Enter opens. */
  @rx accessor active = 0;
  #abort?: AbortController;
  #backend: BackendService;
  #service: ChatsService;
  #router: PreactRouter;

  constructor(
    backend: BackendService,
    service: ChatsService,
    router: PreactRouter,
  ) {
    this.#router = router;
    this.#backend = backend;
    this.#service = service;
  }

  onDestroy() {
    this.#abort?.abort();
  }

  /** Whether commands are listed instead of chats. */
  get commandMode(): boolean {
    return this.query.trim().startsWith("/");
  }

  get items(): Item[] {
    if (!this.commandMode)
      return (this.chats ?? []).map(({ id, title }) => ({
        title,
        href: `/chats/${id}`,
      }));
    const [typed = "", prompt] = this.query.trim().split(/\s+(.*)/);
    if (prompt)
      return typed.toLowerCase() === "/new"
        ? [{ title: "/new", description: `Start a chat: ${prompt}`, prompt }]
        : [];
    return COMMANDS.filter(({ name }) => name.startsWith(typed.toLowerCase()))
      .slice(0, MAX_ITEMS)
      .map((command) => ({
        title: command.name,
        description: command.description,
        href:
          "href" in command
            ? command.href
            : this.#router.href({ overlay: command.overlay }),
      }));
  }

  /** What to say when there are no items. */
  get emptyMessage(): string {
    if (this.commandMode) return "No matching commands";
    if (this.error) return `Unable to search: ${this.error}`;
    return this.chats ? "No matching chats" : "";
  }

  async setQuery(query: string) {
    this.#abort?.abort();
    this.query = query;
    this.active = 0;
    this.error = "";
    const text = query.trim();
    if (!text || this.commandMode) {
      this.chats = null;
      this.searching = false;
      return;
    }
    // The last results stay until the new ones arrive, so the list doesn't flicker.
    this.searching = true;
    const { signal } = (this.#abort = new AbortController());
    await new Promise((resolve) => setTimeout(resolve, SEARCH_DELAY));
    if (signal.aborted) return;
    try {
      const chats = await this.#backend.search(text, signal);
      if (signal.aborted) return;
      this.chats = chats;
    } catch (err) {
      if (signal.aborted) return;
      this.chats = null;
      this.error = err instanceof Error ? err.message : String(err);
    }
    this.active = 0;
    this.searching = false;
  }

  /** Moves the active item by `step`, wrapping around. */
  move(step: number) {
    const count = this.items.length;
    if (count) this.active = (this.active + step + count) % count;
  }

  openActive() {
    // The listed chats may not match what was typed since.
    if (this.searching) return;
    const item = this.items[this.active];
    if (item) this.open(item);
  }

  /** Replaces the palette's history entry, so Back doesn't reopen it. */
  open(item: Item) {
    const href = item.href ?? `/chats/${this.#service.start(item.prompt)}`;
    navigation.navigate(href, { history: "replace" });
  }
}

/** The search and command palette. */
export function Search() {
  const router = useRouter();
  const vm = useViewModel(SearchViewModel, [
    useInject(BackendService),
    useInject(ChatsService),
    router,
  ]);
  const ref = useRef<HTMLDialogElement>(null);
  const { items } = vm;

  useEffect(() => {
    const dialog = ref.current!;
    dialog.showModal();
    return () => dialog.close(); // returns focus to where it was
  }, []);

  return (
    <dialog
      ref={ref}
      className="search"
      aria-label="Search"
      closedby="any"
      // Closing on unmount also fires this, once the element is gone.
      onClose={(e) =>
        e.currentTarget.isConnected && router.closeOutlet("overlay")
      }
    >
      <header className="search-header">
        <input
          role="combobox"
          aria-label="Search"
          aria-expanded={items.length > 0}
          aria-controls="search-items"
          aria-activedescendant={
            items.length ? `search-item-${vm.active}` : undefined
          }
          placeholder="Search"
          autocomplete="off"
          autofocus
          value={vm.query}
          onInput={(e) => vm.setQuery(e.currentTarget.value)}
          onKeyDown={(e) => {
            if (e.isComposing) return;
            if (e.key === "ArrowDown") vm.move(1);
            else if (e.key === "ArrowUp") vm.move(-1);
            else if (e.key === "Enter") vm.openActive();
            else return;
            e.preventDefault();
          }}
        />
        <button aria-label="Close" onClick={() => ref.current?.close()}>
          <Icon name="close" />
        </button>
      </header>
      <div
        id="search-items"
        className="search-items"
        role="listbox"
        aria-label={vm.commandMode ? "Commands" : "Chats"}
      >
        {items.map((item, i) => (
          <a
            key={item.href ?? item.title}
            id={`search-item-${i}`}
            role="option"
            aria-selected={i === vm.active}
            tabIndex={-1}
            href={item.href}
            onMouseMove={() => (vm.active = i)}
            onClick={(e) => {
              // Ctrl, Cmd and Shift still open a new tab or window.
              if (item.href && (e.ctrlKey || e.metaKey || e.shiftKey)) return;
              e.preventDefault();
              vm.open(item);
            }}
          >
            <span>{item.title}</span>
            {item.description && <small>{item.description}</small>}
          </a>
        ))}
      </div>
      <p className="search-empty" role="status">
        {items.length === 0 && vm.emptyMessage}
      </p>
      <footer className="search-hints">
        <span>
          Close <kbd>Esc</kbd>
        </span>
        <span>
          Actions <kbd>/</kbd>
        </span>
      </footer>
    </dialog>
  );
}
