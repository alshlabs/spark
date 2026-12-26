import { h } from "preact";
import { useId, useRef } from "preact/hooks";

/** Moves the focus between the buttons of a menu with the arrow keys. */
export function moveFocus(e: KeyboardEvent & { currentTarget: HTMLElement }) {
  if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
  e.preventDefault();
  const buttons = [...e.currentTarget.querySelectorAll("button")];
  const focused = buttons.findIndex((b) => b === document.activeElement);
  const next = e.key === "ArrowDown" ? focused + 1 : Math.max(focused, 0) - 1;
  buttons.at(next % buttons.length)?.focus();
}

/** A button that opens a list to pick one option from: a bottom sheet on narrow screens. */
export function OptionMenu({
  label,
  options,
  selected,
  error,
  format = (option) => option,
  onSelect,
}: {
  label: string;
  /** Empty while loading. */
  options: string[];
  selected: string;
  error: string;
  /** The text to show for an option. */
  format?: (option: string) => string;
  onSelect: (option: string) => void;
}) {
  const id = useId();
  const menu = useRef<HTMLDivElement>(null);

  return (
    <div className="option-menu">
      <button aria-label={label} aria-haspopup="menu" popovertarget={id}>
        {format(selected)}
      </button>
      <div
        ref={menu}
        id={id}
        className="option-menu-items"
        popover="auto"
        role="menu"
        aria-label={label}
        tabIndex={-1}
        onKeyDown={moveFocus}
        onToggle={(e) => {
          if (e.newState === "open") e.currentTarget.focus();
        }}
      >
        {error ? (
          <p role="alert">{error}</p>
        ) : (
          options.length === 0 && <p>Loading…</p>
        )}
        {options.map((option) => (
          <button
            key={option}
            role="menuitemradio"
            aria-checked={option === selected}
            onClick={() => {
              onSelect(option);
              menu.current?.hidePopover();
            }}
          >
            {format(option)}
          </button>
        ))}
      </div>
    </div>
  );
}
