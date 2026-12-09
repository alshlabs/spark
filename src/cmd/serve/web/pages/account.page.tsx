import { Fragment, h } from "preact";
import { useState } from "preact/hooks";
import { AppLayout, PageHeader } from "../components/app-layout.tsx";
import { UserIcon } from "../components/icons.tsx";

type Role = "Read" | "Write" | "Admin" | "Root";

export function AccountPage() {
  const me: { username: string; role: Role } = {
    username: "admin",
    role: "Admin",
  };
  const [error, setError] = useState<string>();

  function submit(event: SubmitEvent) {
    event.preventDefault();
    setError(undefined);
    (event.currentTarget as HTMLFormElement).reset();
  }

  function checkConfirm(event: Event) {
    const confirm = event.currentTarget as HTMLInputElement;
    const password = confirm.form?.elements.namedItem("password");
    confirm.setCustomValidity(
      password instanceof HTMLInputElement && password.value !== confirm.value
        ? "Passwords do not match"
        : "",
    );
  }

  return (
    <AppLayout>
      <PageHeader icon={<UserIcon />} title="Account" />
      <form class="page-account" onSubmit={submit}>
        {error && <p class="banner error">{error}</p>}
        <label class="field">
          <span>Username</span>
          <input disabled value={me.username} />
        </label>
        <label class="field">
          <span>Role</span>
          <input disabled value={me.role} />
        </label>
        {me.role === "Root" ? (
          <p>
            The root password is set by the SPARK_ROOT_PASSWORD environment
            variable.
          </p>
        ) : (
          <Fragment>
            <label class="field">
              <span>Current password</span>
              <input required type="password" autoComplete="current-password" />
            </label>
            <label class="field">
              <span>New password</span>
              <input
                required
                name="password"
                type="password"
                autoComplete="new-password"
              />
            </label>
            <label class="field">
              <span>Confirm new password</span>
              <input
                required
                type="password"
                autoComplete="new-password"
                onInput={checkConfirm}
              />
            </label>
            <button class="button primary" type="submit">
              Update password
            </button>
          </Fragment>
        )}
      </form>
    </AppLayout>
  );
}
