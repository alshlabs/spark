import { h } from "preact";
import { useState } from "preact/hooks";

export function LoginPage() {
  const [error, setError] = useState<string>();

  function submit(event: SubmitEvent) {
    event.preventDefault();
    setError(undefined);
    navigation.navigate("/");
  }

  return (
    <div class="page-login">
      <form onSubmit={submit}>
        <h1>Sign in</h1>
        {error && <p class="banner error">{error}</p>}
        <label class="field">
          <span>Username</span>
          <input required autoComplete="username" />
        </label>
        <label class="field">
          <span>Password</span>
          <input required type="password" autoComplete="current-password" />
        </label>
        <button class="button primary" type="submit">
          Sign in
        </button>
      </form>
    </div>
  );
}
