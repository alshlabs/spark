import { h } from "preact";
import { useEffect, useState } from "preact/hooks";
import { useRouteParams } from "@alshdavid/rx";
import { deleteSystemPrompt, getSystemPrompt } from "../api.ts";
import type { SystemPrompt } from "../api.ts";
import { AppLayout, PageHeader } from "../components/app-layout.tsx";
import { SystemPromptsIcon } from "../components/icons.tsx";

export function SystemPromptPage() {
  const { id } = useRouteParams();
  const [prompt, setPrompt] = useState<SystemPrompt>();
  const [error, setError] = useState<string>();

  useEffect(() => {
    getSystemPrompt(id)
      .then(setPrompt)
      .catch((e: Error) => setError(e.message));
  }, [id]);

  async function remove() {
    if (!confirm(`Delete the system prompt "${prompt?.name ?? id}"?`)) {
      return;
    }
    try {
      await deleteSystemPrompt(id);
      navigation.navigate("/system-prompts");
    } catch (e) {
      setError((e as Error).message);
    }
  }

  return (
    <AppLayout>
      <PageHeader
        icon={<SystemPromptsIcon />}
        title={prompt?.name ?? "System Prompt"}
      >
        <div class="page-header-actions">
          <a class="button write-only" href={`/system-prompts/${id}/edit`}>
            Edit
          </a>
          <button
            class="button danger write-only"
            disabled={!prompt}
            onClick={remove}
          >
            Delete
          </button>
        </div>
      </PageHeader>
      <div class="page-system-prompt">
        {error && <p class="banner error">{error}</p>}
        {prompt && <p class="system-prompt-text">{prompt.content}</p>}
      </div>
    </AppLayout>
  );
}
