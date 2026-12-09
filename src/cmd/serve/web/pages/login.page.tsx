import { h } from "preact";
import { useState } from "preact/hooks";
import { login } from "../api.ts";

export function LoginPage() {
  const [error, setError] = useState<string>();
  const [submitting, setSubmitting] = useState(false);

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    const form = event.currentTarget as HTMLFormElement;
    const field = (name: string) =>
      (form.elements.namedItem(name) as HTMLInputElement).value;
    setError(undefined);
    setSubmitting(true);
    try {
      await login(field("username"), field("password"));
      navigation.navigate("/");
    } catch (e) {
      setError((e as Error).message);
      setSubmitting(false);
    }
  }

  return (
    <div class="page-login">
      <form
        class={submitting ? "submitting" : undefined}
        inert={submitting}
        onSubmit={submit}
      >
        <h1>Sign in</h1>
        {error && <p class="banner error">{error}</p>}
        <label class="field">
          <span>Username</span>
          <input required name="username" autoComplete="username" />
        </label>
        <label class="field">
          <span>Password</span>
          <input
            required
            name="password"
            type="password"
            autoComplete="current-password"
          />
        </label>
        <button class="button primary" type="submit">
          Sign in
        </button>
      </form>
    </div>
  );
}
