import { h } from "preact";
import { useEffect, useState } from "preact/hooks";
import { useRouteParams } from "@alshdavid/rx";
import {
  createSystemPrompt,
  getSystemPrompt,
  updateSystemPrompt,
} from "../api.ts";
import type { SystemPrompt } from "../api.ts";
import { AppLayout, PageHeader } from "../components/app-layout.tsx";
import { SystemPromptsIcon } from "../components/icons.tsx";

export function SystemPromptNewPage() {
  return (
    <SystemPromptForm
      title="New System Prompt"
      cancelHref="/system-prompts"
      save={async (prompt) => {
        await createSystemPrompt(prompt);
        navigation.navigate("/system-prompts");
      }}
    />
  );
}

export function SystemPromptEditPage() {
  const { id } = useRouteParams();
  const [prompt, setPrompt] = useState<SystemPrompt>();
  const [error, setError] = useState<string>();

  useEffect(() => {
    getSystemPrompt(id)
      .then(setPrompt)
      .catch((e: Error) => setError(e.message));
  }, [id]);

  return (
    <SystemPromptForm
      key={prompt?.id}
      title="Edit System Prompt"
      cancelHref={`/system-prompts/${id}`}
      initial={prompt}
      ready={prompt !== undefined}
      loadError={error}
      save={async (fields) => {
        await updateSystemPrompt(id, fields);
        navigation.navigate(`/system-prompts/${id}`);
      }}
    />
  );
}

/** Name and content fields, with Cancel and Save in the title bar. Disabled until `ready`. */
function SystemPromptForm({
  title,
  cancelHref,
  initial,
  ready = true,
  loadError,
  save,
}: {
  title: string;
  cancelHref: string;
  initial?: SystemPrompt;
  ready?: boolean;
  loadError?: string;
  save: (prompt: { name: string; content: string }) => Promise<void>;
}) {
  const [name, setName] = useState(initial?.name ?? "");
  const [content, setContent] = useState(initial?.content ?? "");
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string>();

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    setSaving(true);
    try {
      await save({ name, content });
    } catch (e) {
      setError((e as Error).message);
      setSaving(false);
    }
  }

  return (
    <AppLayout>
      <PageHeader icon={<SystemPromptsIcon />} title={title}>
        <div class="page-header-actions">
          <a class="button" href={cancelHref}>
            Cancel
          </a>
          <button
            class="button primary write-only"
            type="submit"
            form="system-prompt-form"
            disabled={saving || !ready}
          >
            {saving ? "Saving…" : "Save"}
          </button>
        </div>
      </PageHeader>
      <form
        id="system-prompt-form"
        class="page-system-prompt-form"
        onSubmit={submit}
      >
        {(error ?? loadError) && (
          <p class="banner error">{error ?? loadError}</p>
        )}
        <label class="field">
          <span>Name</span>
          <input
            required
            disabled={!ready}
            value={name}
            onInput={(e) => setName(e.currentTarget.value)}
          />
        </label>
        <label class="field system-prompt-content-field">
          <span>Content</span>
          <textarea
            required
            disabled={!ready}
            value={content}
            onInput={(e) => setContent(e.currentTarget.value)}
          />
        </label>
      </form>
    </AppLayout>
  );
}
