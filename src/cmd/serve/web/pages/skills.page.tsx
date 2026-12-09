import { h } from "preact";
import { useEffect, useState } from "preact/hooks";
import { listSkills } from "../api.ts";
import type { Skill } from "../api.ts";
import { AppLayout, PageHeader } from "../components/app-layout.tsx";
import { SkillsIcon } from "../components/icons.tsx";
import { ItemList } from "../components/item-list.tsx";

export function SkillsPage() {
  const [skills, setSkills] = useState<Skill[]>();
  const [error, setError] = useState<string>();

  useEffect(() => {
    listSkills()
      .then(setSkills)
      .catch((e: Error) => setError(e.message));
  }, []);

  return (
    <AppLayout>
      <PageHeader icon={<SkillsIcon />} title="Skills">
        <a class="button write-only" href="/skills/new">
          Create
        </a>
      </PageHeader>
      <div class="page-items">
        {error && <p class="banner error">{error}</p>}
        {skills && (
          <ItemList
            empty="No skills"
            items={skills.map((skill) => ({
              id: skill.id,
              name: skill.name,
              href: `/skills/${skill.id}`,
            }))}
          />
        )}
      </div>
    </AppLayout>
  );
}
