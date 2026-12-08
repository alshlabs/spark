import { h } from "preact";
import { AppLayout, PageHeader } from "../components/app-layout.tsx";
import { UsersIcon } from "../components/icons.tsx";
import { ItemList } from "../components/item-list.tsx";

export function UsersPage() {
  return (
    <AppLayout>
      <PageHeader icon={<UsersIcon />} title="Users">
        <a class="button" href="/users/new">
          Create
        </a>
      </PageHeader>
      <div class="page-items">
        <ItemList empty="No users" items={[]} />
      </div>
    </AppLayout>
  );
}
