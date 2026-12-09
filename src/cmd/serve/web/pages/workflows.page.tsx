import { Fragment, h } from "preact";
import { useEffect, useState } from "preact/hooks";
import { listWorkflows } from "../api.ts";
import type { BrokenWorkflow, Workflow } from "../api.ts";
import { AppLayout, PageHeader } from "../components/app-layout.tsx";
import { WorkflowIcon } from "../components/icons.tsx";
import { ItemList } from "../components/item-list.tsx";

export function WorkflowsPage() {
  const [workflows, setWorkflows] = useState<(Workflow | BrokenWorkflow)[]>();
  const [error, setError] = useState<string>();

  useEffect(() => {
    listWorkflows()
      .then(setWorkflows)
      .catch((e: Error) => setError(e.message));
  }, []);

  return (
    <AppLayout>
      <PageHeader icon={<WorkflowIcon />} title="Workflows">
        <a class="button write-only" href="/workflows/new">
          Create
        </a>
      </PageHeader>
      <div class="page-items">
        {error && <p class="banner error">{error}</p>}
        {workflows && (
          <Fragment>
            <ItemList
              empty="No workflows"
              items={workflows
                .filter((item): item is Workflow => !("error" in item))
                .map((workflow) => ({
                  id: workflow.id,
                  name: workflow.name,
                  href: `/workflows/${workflow.id}`,
                }))}
            />
            {workflows
              .filter((item) => "error" in item)
              .map((item) => (
                <p class="banner error" key={item.id}>
                  {item.id}: {item.error}
                </p>
              ))}
          </Fragment>
        )}
      </div>
    </AppLayout>
  );
}
