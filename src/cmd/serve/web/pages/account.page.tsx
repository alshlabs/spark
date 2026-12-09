import { Fragment, h } from "preact";
import { useEffect, useState } from "preact/hooks";
import { changePassword, getMe, type User } from "../api.ts";
import { AppLayout, PageHeader } from "../components/app-layout.tsx";
import { UserIcon } from "../components/icons.tsx";

export function AccountPage() {
  const [me, setMe] = useState<Omit<User, "id">>();
  const [error, setError] = useState<string>();
  const [saved, setSaved] = useState(false);

  useEffect(() => {
    getMe()
      .then(setMe)
      .catch((e: Error) => setError(e.message));
  }, []);

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    const form = event.currentTarget as HTMLFormElement;
    const field = (name: string) =>
      (form.elements.namedItem(name) as HTMLInputElement).value;
    setError(undefined);
    setSaved(false);
    try {
      await changePassword(field("current"), field("password"));
      form.reset();
      setSaved(true);
    } catch (e) {
      setError((e as Error).message);
    }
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
        {saved && <p>Password updated.</p>}
        {me && (
          <Fragment>
            <label class="field">
              <span>Username</span>
              <input disabled value={me.username} />
            </label>
            <label class="field">
              <span>Role</span>
              <input disabled value={me.role} />
            </label>
          </Fragment>
        )}
        {me?.role === "Root" ? (
          <p>
            The root password is set by the SPARK_ROOT_PASSWORD environment
            variable.
          </p>
        ) : (
          me && (
            <Fragment>
              <label class="field">
                <span>Current password</span>
                <input
                  required
                  name="current"
                  type="password"
                  autoComplete="current-password"
                />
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
          )
        )}
      </form>
    </AppLayout>
  );
}
