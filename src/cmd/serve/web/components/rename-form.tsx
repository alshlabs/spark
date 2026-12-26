import { h } from "preact";
import { useState } from "preact/hooks";

export function RenameForm({
  title,
  autofocus,
  requireChange,
  onSave,
}: {
  title: string;
  autofocus?: boolean;
  /** Whether Save is disabled while the name is still `title`. */
  requireChange?: boolean;
  /** Rejects with the message to show if the name can't be saved. */
  onSave: (title: string) => Promise<void>;
}) {
  const [value, setValue] = useState(title);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");

  async function save(name: string) {
    setSaving(true);
    setError("");
    try {
      await onSave(name);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setSaving(false);
    }
  }

  return (
    <form
      className="rename-form"
      onSubmit={(e) => {
        e.preventDefault();
        save(String(new FormData(e.currentTarget).get("title")));
      }}
    >
      <input
        name="title"
        aria-label="Name"
        defaultValue={title}
        autocomplete="off"
        required
        readOnly={saving}
        autofocus={autofocus}
        onInput={(e) => setValue(e.currentTarget.value)}
        onFocus={(e) => e.currentTarget.select()}
      />
      <button
        type="submit"
        disabled={saving || (requireChange && value.trim() === title)}
      >
        {saving ? "Saving…" : "Save"}
      </button>
      {error && <p role="alert">{error}</p>}
    </form>
  );
}
