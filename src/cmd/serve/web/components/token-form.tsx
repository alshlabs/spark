import { h } from "preact";
import { useState } from "preact/hooks";

export function TokenForm({
  name,
  onSave,
}: {
  name: string;
  /** Rejects with the message to show if the token can't be saved. */
  onSave: (token: string) => Promise<void>;
}) {
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");

  async function save(token: string) {
    setSaving(true);
    setError("");
    try {
      await onSave(token);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setSaving(false);
    }
  }

  return (
    <form
      className="token-form"
      onSubmit={(e) => {
        e.preventDefault();
        save(String(new FormData(e.currentTarget).get("token")));
      }}
      onReset={() => setError("")}
    >
      <input
        type="password"
        name="token"
        placeholder={name}
        aria-label={name}
        autocomplete="off"
        required
        readOnly={saving}
      />
      <button type="submit" disabled={saving}>
        {saving ? "Checking…" : "Save"}
      </button>
      {error && <p role="alert">{error}</p>}
    </form>
  );
}
