import { h } from "preact";
import { AppLayout, PageHeader } from "../components/app-layout.tsx";
import { UsersIcon } from "../components/icons.tsx";

export function UserNewPage() {
  function submit(event: SubmitEvent) {
    event.preventDefault();
    navigation.navigate("/users");
  }

  return (
    <AppLayout>
      <PageHeader icon={<UsersIcon />} title="New User" />
      <form class="page-user-form" onSubmit={submit}>
        <label class="field">
          <span>Username</span>
          <input required autoComplete="off" />
        </label>
        <label class="field">
          <span>Password</span>
          <input required type="password" autoComplete="new-password" />
        </label>
        <label class="field">
          <span>Permissions</span>
          <select defaultValue="read">
            <option value="read">Read</option>
            <option value="write">Write</option>
            <option value="admin">Admin</option>
          </select>
        </label>
        <button class="button primary" type="submit">
          Create
        </button>
      </form>
    </AppLayout>
  );
}
