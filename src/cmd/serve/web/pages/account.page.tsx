import { h } from "preact";
import { AppLayout, PageHeader } from "../components/app-layout.tsx";
import { UserIcon } from "../components/icons.tsx";

export function AccountPage() {
  function submit(event: SubmitEvent) {
    event.preventDefault();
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
      </form>
    </AppLayout>
  );
}
