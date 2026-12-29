import { h } from "preact";
import { useId, useRef, useState } from "preact/hooks";
import { DeleteForm } from "./delete-form.tsx";
import { Dialog } from "./dialog.tsx";
import { Icon, type IconName } from "./icon.tsx";
import { RenameForm } from "./rename-form.tsx";

type MenuItem = {
  label: string;
  icon: IconName;
  key?: string;
  narrowOnly?: boolean;
};

// The shortcuts work while the menu is open.
const ITEMS: MenuItem[] = [
  { label: "Pin", icon: "pin", key: "P" },
  { label: "Rename", icon: "pencil", key: "R" },
  { label: "Share session", icon: "share", narrowOnly: true },
  { label: "Delete", icon: "trash", key: "Backspace" },
];

/** The "…" button and its menu, which is a bottom sheet on narrow screens. */
export function ChatMenu({
  title,
  pinned,
  onPin,
  onRename,
  onDelete,
  onShare,
}: {
  /** The chat's name. */
  title: string;
  pinned: boolean;
  /** Rejects with the message to show if the chat can't be pinned or unpinned. */
  onPin: (pinned: boolean) => Promise<void>;
  /** Rejects with the message to show if the chat can't be renamed. */
  onRename: (title: string) => Promise<void>;
  /** Rejects with the message to show if the chat can't be deleted. */
  onDelete: () => Promise<void>;
  onShare: () => void;
}) {
  const [renaming, setRenaming] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const [pinError, setPinError] = useState("");
  const id = useId();
  const menu = useRef<HTMLDivElement>(null);

  const onKeyDown = (e: KeyboardEvent) => {
    if (e.ctrlKey || e.metaKey || e.altKey) return;
    const buttons = [...menu.current!.querySelectorAll("button")].filter((b) =>
      b.checkVisibility(),
    );
    const focused = buttons.findIndex((b) => b === document.activeElement);

    if (e.key === "ArrowDown") {
      buttons[(focused + 1) % buttons.length].focus();
    } else if (e.key === "ArrowUp") {
      buttons.at(focused > 0 ? focused - 1 : -1)!.focus();
    } else {
      const button = buttons.find(
        (b) => b.ariaKeyShortcuts?.toLowerCase() === e.key.toLowerCase(),
      );
      if (!button) return;
      button.click();
    }
    e.preventDefault();
  };

  return (
    <div className="chat-menu">
      <button
        className="chat-menu-button"
        aria-label="Chat options"
        aria-haspopup="menu"
        popovertarget={id}
      >
        <Icon name="dots" />
      </button>
      <div
        ref={menu}
        id={id}
        className="chat-menu-items"
        popover="auto"
        role="menu"
        aria-label="Chat options"
        onKeyDown={onKeyDown}
        onToggle={(e) =>
          e.newState === "open" &&
          e.currentTarget.querySelector("button")?.focus()
        }
      >
        {ITEMS.map(({ label, icon, key, narrowOnly }) => (
          <button
            key={label}
            className={narrowOnly ? "narrow-only" : undefined}
            role="menuitem"
            aria-keyshortcuts={key}
            onMouseEnter={(e) => e.currentTarget.focus()}
            onClick={() => {
              menu.current?.hidePopover();
              if (label === "Pin")
                onPin(!pinned).catch((err) =>
                  setPinError(err instanceof Error ? err.message : String(err)),
                );
              if (label === "Rename") setRenaming(true);
              if (label === "Share session") onShare();
              if (label === "Delete") setDeleting(true);
            }}
          >
            <Icon name={icon} size={16} />
            {label === "Pin" && pinned ? "Unpin" : label}
            {key && <kbd>{key}</kbd>}
          </button>
        ))}
      </div>
      {pinError && (
        <Dialog
          title={pinned ? "Unable to unpin chat" : "Unable to pin chat"}
          small
          onClose={() => setPinError("")}
        >
          <p className="chat-menu-error" role="alert">
            {pinError}
          </p>
        </Dialog>
      )}
      {renaming && (
        <Dialog title="Rename chat" small onClose={() => setRenaming(false)}>
          <RenameForm
            title={title}
            autofocus
            onSave={async (title) => {
              await onRename(title);
              setRenaming(false);
            }}
          />
        </Dialog>
      )}
      {deleting && (
        <Dialog title="Delete chat" small onClose={() => setDeleting(false)}>
          <DeleteForm
            title={title}
            onDelete={onDelete}
            onCancel={() => setDeleting(false)}
          />
        </Dialog>
      )}
    </div>
  );
}
