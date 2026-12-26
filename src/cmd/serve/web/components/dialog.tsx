import { h, type ComponentChildren } from "preact";
import { useEffect, useRef } from "preact/hooks";
import { Icon } from "./icon.tsx";

/** A modal that is open while mounted. `onClose` must unmount it. */
export function Dialog({
  title,
  small,
  onClose,
  children,
}: {
  title: string;
  /** Sized to its content, instead of the same size whatever it holds. */
  small?: boolean;
  onClose: () => void;
  children: ComponentChildren;
}) {
  const ref = useRef<HTMLDialogElement>(null);

  useEffect(() => {
    const dialog = ref.current!;
    dialog.showModal();
    // Not the close button.
    if (!dialog.querySelector("[autofocus]")) dialog.focus();
    return () => dialog.close(); // returns focus to where it was
  }, []);

  return (
    <dialog
      ref={ref}
      className={"dialog" + (small ? " small" : "")}
      aria-label={title}
      closedby="any"
      tabIndex={-1}
      // Closing on unmount also fires this, once the element is gone.
      onClose={(e) => e.currentTarget.isConnected && onClose()}
    >
      <header className="dialog-header">
        <h2>{title}</h2>
        <button aria-label="Close" onClick={() => ref.current?.close()}>
          <Icon name="close" />
        </button>
      </header>
      {children}
    </dialog>
  );
}
