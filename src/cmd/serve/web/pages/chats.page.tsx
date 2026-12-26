import { h } from "preact";
import { rx, useInject, useViewModel } from "../libs/rx.ts";
import { BackendService } from "../services/backend.service.ts";
import { ChatList, ChatsService } from "../services/chats.service.ts";
import { Icon } from "../components/icon.tsx";

const PAGE_SIZE = 30;

const errorMessage = (err: unknown) =>
  err instanceof Error ? err.message : String(err);

const relativeTime = new Intl.RelativeTimeFormat("en");

function ago(unixSeconds: number): string {
  const minutes = Math.floor((Date.now() / 1000 - unixSeconds) / 60);
  if (minutes < 1) return "Just now";
  if (minutes < 60) return relativeTime.format(-minutes, "minute");
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return relativeTime.format(-hours, "hour");
  return relativeTime.format(-Math.floor(hours / 24), "day");
}

export class ChatsPageViewModel {
  @rx accessor list: ChatList;
  /** Ids of the selected chats, some perhaps deleted elsewhere since. */
  @rx accessor marked: string[] = [];
  @rx accessor deleting = false;
  @rx accessor deleteError = "";
  #service: ChatsService;
  #untrack?: () => void;

  constructor(backend: BackendService, service: ChatsService) {
    this.#service = service;
    this.list = new ChatList(backend, PAGE_SIZE);
  }

  onInit() {
    this.#untrack = this.#service.track(this.list);
    void this.list.load();
  }

  onDestroy() {
    this.#untrack?.();
  }

  /** Ids of the selected chats. */
  get selected(): string[] {
    return this.marked.filter((id) =>
      this.list.chats.some((chat) => chat.id === id),
    );
  }

  toggle(id: string) {
    this.deleteError = "";
    this.marked = this.selected.includes(id)
      ? this.selected.filter((other) => other !== id)
      : [...this.selected, id];
  }

  clearSelection() {
    this.deleteError = "";
    this.marked = [];
  }

  async deleteSelected() {
    const ids = this.selected;
    const what = ids.length === 1 ? "this chat" : `these ${ids.length} chats`;
    if (!confirm(`Delete ${what}? This can't be undone.`)) return;
    this.deleting = true;
    this.deleteError = "";
    try {
      for (const id of ids) await this.#service.delete(id);
    } catch (err) {
      this.deleteError = errorMessage(err);
    }
    this.deleting = false;
    if (this.list.chats.length === 0 && this.list.hasMore)
      await this.list.load();
  }
}

export function ChatsPage() {
  const vm = useViewModel(ChatsPageViewModel, [
    useInject(BackendService),
    useInject(ChatsService),
  ]);
  const { list } = vm;

  return (
    <main className="chats">
      <div className="chats-content">
        <header className="chats-header">
          <h1>Recents</h1>
          <a className="chats-new" href="/">
            New chat
          </a>
        </header>
        <ul className="chats-list">
          {list.chats.map((chat) => (
            <li key={chat.id}>
              <label className="chats-select">
                <input
                  type="checkbox"
                  aria-label={`Select ${chat.title}`}
                  checked={vm.selected.includes(chat.id)}
                  disabled={vm.deleting}
                  onChange={() => vm.toggle(chat.id)}
                />
              </label>
              <a
                href={`/chats/${chat.id}`}
                onClick={(e) => {
                  // Ctrl, Cmd and Shift still open a new tab or window.
                  if (
                    !vm.selected.length ||
                    e.ctrlKey ||
                    e.metaKey ||
                    e.shiftKey
                  )
                    return;
                  e.preventDefault();
                  if (!vm.deleting) vm.toggle(chat.id);
                }}
              >
                <span className="chats-title">{chat.title}</span>
                {chat.pinned && (
                  <span className="chats-pinned" role="img" aria-label="Pinned">
                    <Icon name="pin" size={14} />
                  </span>
                )}
                <time dateTime={new Date(chat.updatedAt * 1000).toISOString()}>
                  {ago(chat.updatedAt)}
                </time>
              </a>
            </li>
          ))}
        </ul>
        {!list.loading &&
          !list.error &&
          !list.hasMore &&
          list.chats.length === 0 && (
            <p className="chats-empty">No chats yet</p>
          )}
        {list.error && (
          <p className="chats-error" role="alert">
            Unable to load the chats: {list.error}
          </p>
        )}
        {(list.hasMore || list.error) && (
          <button
            className="chats-more"
            disabled={list.loading || vm.deleting}
            onClick={() => list.load()}
          >
            {list.error ? "Try again" : list.loading ? "Loading…" : "Show more"}
          </button>
        )}
        {vm.selected.length > 0 && (
          <div
            className="chats-toolbar"
            role="toolbar"
            aria-label="Selected chats"
          >
            <span role="status">{vm.selected.length} selected</span>
            {vm.deleteError && (
              <span className="chats-error" role="alert">
                {vm.deleteError}
              </span>
            )}
            <button
              className="chats-delete"
              disabled={vm.deleting || list.loading}
              onClick={() => vm.deleteSelected()}
            >
              <Icon name="trash" size={16} />
              {vm.deleting ? "Deleting…" : "Delete"}
            </button>
            <button
              aria-label="Clear selection"
              disabled={vm.deleting}
              onClick={() => vm.clearSelection()}
            >
              <Icon name="close" size={14} />
            </button>
          </div>
        )}
      </div>
    </main>
  );
}
