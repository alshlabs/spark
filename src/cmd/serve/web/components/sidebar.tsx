import { h } from "preact";
import { useEffect, useState } from "preact/hooks";
import { ChatMenu } from "./chat-menu.tsx";
import { Icon } from "./icon.tsx";

// Same width as the media queries in sidebar.scss and home.page.scss.
const narrowScreen = matchMedia("(max-width: 768px)");

const collapsedKey = "sidebar-collapsed";

/** Always collapsed on a narrow screen, otherwise as the user left it. */
const startsCollapsed = () =>
  narrowScreen.matches || localStorage.getItem(collapsedKey) === "true";

export type RecentChat = {
  id: string;
  title: string;
  pinned?: boolean;
  unread?: boolean;
};

export function Sidebar({
  title,
  recents,
  error,
  hasMore,
  loading,
  onShowMore,
  onPin,
  onRename,
  onDelete,
  onShare,
  currentId,
  allChats = false,
  userName,
  searchHref,
  settingsHref,
}: {
  /** The app's name. */
  title: string;
  recents: RecentChat[];
  /** Why the recent chats are missing; empty if they are not. */
  error: string;
  /** Whether there are older chats to show. */
  hasMore: boolean;
  /** Whether chats are being loaded. */
  loading: boolean;
  onShowMore: () => void;
  /** Rejects with the message to show if the chat can't be pinned or unpinned. */
  onPin: (id: string, pinned: boolean) => Promise<void>;
  /** Rejects with the message to show if the chat can't be renamed. */
  onRename: (id: string, title: string) => Promise<void>;
  /** Rejects with the message to show if the chat can't be deleted. */
  onDelete: (id: string) => Promise<void>;
  onShare: (id: string) => void;
  /** The open chat, if any. */
  currentId?: string;
  /** Whether the list of all chats is open. */
  allChats?: boolean;
  userName: string;
  searchHref: string;
  settingsHref: string;
}) {
  const [collapsed, setCollapsed] = useState(startsCollapsed);

  useEffect(() => {
    const onChange = () => setCollapsed(startsCollapsed());
    narrowScreen.addEventListener("change", onChange);
    return () => narrowScreen.removeEventListener("change", onChange);
  }, []);

  const onToggle = () => {
    setCollapsed(!collapsed);
    // On a narrow screen it is only opened for a moment, so that isn't kept.
    if (!narrowScreen.matches)
      localStorage.setItem(collapsedKey, String(!collapsed));
  };

  // On a narrow screen the sidebar covers the page being opened.
  const onNavigate = () => setCollapsed(collapsed || narrowScreen.matches);

  return (
    <aside className={"sidebar" + (collapsed ? " collapsed" : "")}>
      <header className="sidebar-header">
        <button
          className="sidebar-toggle"
          aria-label="Toggle sidebar"
          aria-expanded={!collapsed}
          onClick={onToggle}
        >
          <Icon name="sidebar" />
        </button>
        <a className="sidebar-title" href="/" onClick={onNavigate}>
          {title}
        </a>
      </header>

      <a
        className={"sidebar-item" + (currentId || allChats ? "" : " selected")}
        href="/"
        aria-label="New"
        onClick={onNavigate}
      >
        <Icon name="plus" />
        <span className="sidebar-label">New</span>
      </a>
      <a className="sidebar-item" href={searchHref} aria-label="Search">
        <Icon name="search" />
        <span className="sidebar-label">Search</span>
      </a>

      <header className="sidebar-heading">
        Chats
        <a
          href="/chats"
          aria-current={allChats ? "page" : undefined}
          onClick={onNavigate}
        >
          View all
        </a>
      </header>
      <nav className="sidebar-recents" aria-label="Chats">
        {recents.map((chat) => (
          <div
            key={chat.id}
            className={
              "sidebar-item" + (chat.id === currentId ? " selected" : "")
            }
          >
            <a
              className="sidebar-chat"
              href={`/chats/${chat.id}`}
              title={chat.title}
              aria-current={chat.id === currentId ? "page" : undefined}
              onClick={onNavigate}
            >
              <span className="sidebar-label">{chat.title}</span>
              {chat.pinned && (
                <span className="sidebar-pinned" role="img" aria-label="Pinned">
                  <Icon name="pin" size={14} />
                </span>
              )}
              {chat.unread && (
                <span className="sidebar-unread" aria-label="Unread"></span>
              )}
            </a>
            <ChatMenu
              title={chat.title}
              pinned={!!chat.pinned}
              onPin={(pinned) => onPin(chat.id, pinned)}
              onRename={(title) => onRename(chat.id, title)}
              onDelete={() => onDelete(chat.id)}
              onShare={() => onShare(chat.id)}
            />
          </div>
        ))}
        {error && (
          <p className="sidebar-error" role="alert">
            {error}
          </p>
        )}
        {hasMore && (
          <button
            className="sidebar-item sidebar-more"
            disabled={loading}
            onClick={onShowMore}
          >
            {loading ? "Loading…" : "Show more"}
          </button>
        )}
      </nav>

      <a
        className="sidebar-footer"
        href={settingsHref}
        aria-label={`Settings, ${userName}`}
      >
        <span className="sidebar-avatar">{userName.charAt(0)}</span>
        <span className="sidebar-user">{userName}</span>
        <Icon name="gear" />
      </a>
    </aside>
  );
}
