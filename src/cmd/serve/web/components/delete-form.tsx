import { h } from "preact";
import { useState } from "preact/hooks";

export function DeleteForm({
  title,
  onDelete,
  onCancel,
}: {
  title: string;
  /** Rejects with the message to show if the chat can't be deleted. */
  onDelete: () => Promise<void>;
  onCancel: () => void;
}) {
  const [deleting, setDeleting] = useState(false);
  const [error, setError] = useState("");

  async function submit() {
    setDeleting(true);
    setError("");
    try {
      await onDelete();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setDeleting(false);
    }
  }

  return (
    <form
      className="delete-form"
      onSubmit={(e) => {
        e.preventDefault();
        submit();
      }}
    >
      <p>Delete “{title}”? This can't be undone.</p>
      {error && (
        <p className="delete-form-error" role="alert">
          {error}
        </p>
      )}
      <button type="button" onClick={onCancel}>
        Cancel
      </button>
      <button type="submit" disabled={deleting}>
        {deleting ? "Deleting…" : "Delete"}
      </button>
    </form>
  );
}
