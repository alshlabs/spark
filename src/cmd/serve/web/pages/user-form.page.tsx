import { useRouteParams } from "@alshdavid/rx";
import { h } from "preact";
import { useEffect, useState } from "preact/hooks";
import {
  createUser,
  deleteUser,
  getUser,
  type Role,
  updateUser,
  type User,
} from "../api.ts";
import { AppLayout, PageHeader } from "../components/app-layout.tsx";
import { UsersIcon } from "../components/icons.tsx";

type Fields = { username: string; password: string; role: Role };

export function UserNewPage() {
  return (
    <AppLayout>
      <PageHeader icon={<UsersIcon />} title="New User" />
      <UserForm
        submitLabel="Create"
        save={async (fields) => {
          await createUser(fields);
          navigation.navigate("/users");
        }}
      />
    </AppLayout>
  );
}

export function UserPage() {
  const { id } = useRouteParams();
  const [user, setUser] = useState<User>();
  const [error, setError] = useState<string>();

  useEffect(() => {
    getUser(id)
      .then(setUser)
      .catch((e: Error) => setError(e.message));
  }, [id]);

  async function remove() {
    if (!confirm(`Delete the user "${user?.username ?? id}"?`)) {
      return;
    }
    try {
      await deleteUser(id);
      navigation.navigate("/users");
    } catch (e) {
      setError((e as Error).message);
    }
  }

  return (
    <AppLayout>
      <PageHeader icon={<UsersIcon />} title={user?.username ?? "User"}>
        <button class="button danger" disabled={!user} onClick={remove}>
          Delete
        </button>
      </PageHeader>
      {error && (
        <div class="page-user-form">
          <p class="banner error">{error}</p>
        </div>
      )}
      {user && (
        <UserForm
          key={user.id}
          initial={user}
          submitLabel="Save"
          save={async ({ password, ...fields }) => {
            await updateUser(id, password ? { ...fields, password } : fields);
            navigation.navigate("/users");
          }}
        />
      )}
    </AppLayout>
  );
}

/** Username, password and role fields. Given `initial`, an empty password keeps the current one. */
function UserForm({
  initial,
  submitLabel,
  save,
}: {
  initial?: User;
  submitLabel: string;
  save: (fields: Fields) => Promise<void>;
}) {
  const [error, setError] = useState<string>();
  const [saving, setSaving] = useState(false);

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    const form = event.currentTarget as HTMLFormElement;
    const field = (name: string) =>
      (form.elements.namedItem(name) as HTMLInputElement).value;
    setError(undefined);
    setSaving(true);
    try {
      await save({
        username: field("username"),
        password: field("password"),
        role: field("role") as Role,
      });
    } catch (e) {
      setError((e as Error).message);
    } finally {
      setSaving(false);
    }
  }

  return (
    <form class="page-user-form" onSubmit={submit}>
      {error && <p class="banner error">{error}</p>}
      <label class="field">
        <span>Username</span>
        <input
          required
          name="username"
          autoComplete="off"
          defaultValue={initial?.username}
        />
      </label>
      <label class="field">
        <span>Password</span>
        <input
          required={!initial}
          name="password"
          type="password"
          autoComplete="new-password"
          placeholder={
            initial ? "Leave empty to keep the current password" : ""
          }
        />
      </label>
      <label class="field">
        <span>Role</span>
        <select name="role" defaultValue={initial?.role ?? "Read"}>
          <option value="Read">Read</option>
          <option value="Write">Write</option>
          <option value="Admin">Admin</option>
        </select>
      </label>
      <button class="button primary" type="submit" disabled={saving}>
        {saving ? "Saving…" : submitLabel}
      </button>
    </form>
  );
}
