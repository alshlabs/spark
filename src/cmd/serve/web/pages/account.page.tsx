import { Fragment, h } from "preact";
import { useEffect, useState } from "preact/hooks";
import {
  type ApiToken,
  changePassword,
  createApiToken,
  deleteApiToken,
  getMe,
  listApiTokens,
  type User,
} from "../api.ts";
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
      {me && <ApiTokens />}
    </AppLayout>
  );
}

function ApiTokens() {
  const [tokens, setTokens] = useState<ApiToken[]>();
  const [created, setCreated] = useState<string>();
  const [copied, setCopied] = useState(false);
  const [error, setError] = useState<string>();

  useEffect(() => {
    listApiTokens()
      .then(setTokens)
      .catch((e: Error) => setError(e.message));
  }, []);

  async function create(event: SubmitEvent) {
    event.preventDefault();
    const form = event.currentTarget as HTMLFormElement;
    const name = (form.elements.namedItem("name") as HTMLInputElement).value;
    setError(undefined);
    try {
      const { token, ...saved } = await createApiToken(name);
      setTokens((tokens) => [saved, ...(tokens ?? [])]);
      setCreated(token);
      setCopied(false);
      form.reset();
    } catch (e) {
      setError((e as Error).message);
    }
  }

  async function remove(token: ApiToken) {
    if (!confirm(`Delete the API token "${token.name}"?`)) {
      return;
    }
    setError(undefined);
    try {
      await deleteApiToken(token.id);
      setTokens((tokens) => tokens?.filter((t) => t.id !== token.id));
    } catch (e) {
      setError((e as Error).message);
    }
  }

  async function copy() {
    if (created === undefined) {
      return;
    }
    await navigator.clipboard.writeText(created);
    setCopied(true);
  }

  return (
    <section class="account-tokens">
      <h2>API tokens</h2>
      <p class="account-tokens-hint">
        Use a token instead of signing in when calling the API:{" "}
        <code>Authorization: Bearer &lt;token&gt;</code>. A token acts as you,
        with your current role.
      </p>
      {error && <p class="banner error">{error}</p>}
      {created && (
        <div class="account-tokens-created">
          <p>Copy this token now; it won't be shown again.</p>
          <div class="account-tokens-secret">
            <input
              readOnly
              value={created}
              onFocus={(e) => e.currentTarget.select()}
            />
            <button class="button" type="button" onClick={copy}>
              {copied ? "Copied" : "Copy"}
            </button>
          </div>
        </div>
      )}
      <form class="account-tokens-create" onSubmit={create}>
        <input
          required
          name="name"
          maxLength={100}
          placeholder="Token name, e.g. CI pipeline"
        />
        <button class="button primary" type="submit">
          Create token
        </button>
      </form>
      {tokens === undefined ? null : tokens.length === 0 ? (
        <p class="account-tokens-empty">No API tokens yet.</p>
      ) : (
        <ul class="account-tokens-list">
          {tokens.map((token) => (
            <li key={token.id}>
              <span class="account-tokens-name">{token.name}</span>
              <span class="account-tokens-date">
                Created {new Date(token.created_at).toLocaleDateString()}
              </span>
              <button
                class="button danger"
                type="button"
                onClick={() => remove(token)}
              >
                Delete
              </button>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
