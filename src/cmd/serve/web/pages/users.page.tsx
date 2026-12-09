import { h } from "preact";
import { useEffect, useState } from "preact/hooks";
import { listUsers, type User } from "../api.ts";
import { AppLayout, PageHeader } from "../components/app-layout.tsx";
import { UsersIcon } from "../components/icons.tsx";
import { ItemList } from "../components/item-list.tsx";

export function UsersPage() {
  const [users, setUsers] = useState<User[]>();
  const [error, setError] = useState<string>();

  useEffect(() => {
    listUsers()
      .then(setUsers)
      .catch((e: Error) => setError(e.message));
  }, []);

  return (
    <AppLayout>
      <PageHeader icon={<UsersIcon />} title="Users">
        <a class="button" href="/users/new">
          Create
        </a>
      </PageHeader>
      <div class="page-items">
        {error && <p class="banner error">{error}</p>}
        {users && (
          <ItemList
            empty="No users"
            items={users.map((user) => ({
              id: user.id,
              name: `${user.username} · ${user.role}`,
              href: `/users/${user.id}`,
            }))}
          />
        )}
      </div>
    </AppLayout>
  );
}
