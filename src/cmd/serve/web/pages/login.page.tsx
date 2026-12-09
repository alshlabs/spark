import { h } from "preact";

export function LoginPage() {
  function submit(event: SubmitEvent) {
    event.preventDefault();
    navigation.navigate("/");
  }

  return (
    <div class="page-login">
      <form onSubmit={submit}>
        <h1>Sign in</h1>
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
