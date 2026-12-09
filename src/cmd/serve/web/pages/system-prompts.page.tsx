import { h } from "preact";
import { useEffect, useState } from "preact/hooks";
import { listSystemPrompts } from "../api.ts";
import type { SystemPrompt } from "../api.ts";
import { AppLayout, PageHeader } from "../components/app-layout.tsx";
import { SystemPromptsIcon } from "../components/icons.tsx";
import { ItemList } from "../components/item-list.tsx";

export function SystemPromptsPage() {
  const [prompts, setPrompts] = useState<SystemPrompt[]>();
  const [error, setError] = useState<string>();

  useEffect(() => {
    listSystemPrompts()
      .then(setPrompts)
      .catch((e: Error) => setError(e.message));
  }, []);

  return (
    <AppLayout>
      <PageHeader icon={<SystemPromptsIcon />} title="System Prompts">
        <a class="button write-only" href="/system-prompts/new">
          Create
        </a>
      </PageHeader>
      <div class="page-items">
        {error && <p class="banner error">{error}</p>}
        {prompts && (
          <ItemList
            empty="No system prompts"
            items={prompts.map((prompt) => ({
              id: prompt.id,
              name: prompt.name,
              href: `/system-prompts/${prompt.id}`,
            }))}
          />
        )}
      </div>
    </AppLayout>
  );
}
