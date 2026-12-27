# Spark

A web GUI for LLMs: a Rust web server with a Preact front end, shipped as a single binary.

![Spark home page with the chat sidebar and message box](site/assets/screenshot-home.d1d3e2f8.png)

![A Spark conversation showing a rendered flowchart](site/assets/screenshot-chat.c0bdea2d.png)

- `spark serve` runs an HTTP API under `/api/*` and serves the web UI for every other path.
- `spark upgrade` replaces the binary with the latest [release](https://github.com/alshlabs/spark/releases); `--check` only reports whether there is one.

## Run

```bash
export PATH="$PWD/bin:$PATH"
spark serve           # http://localhost:8080
sparkw serve          # restart on .rs changes (needs watchexec)
```

`serve` takes `--address` (default `127.0.0.1`) and `--port` (default `8080`), plus the Spark Chat (`/iframe`) settings in [docs/iframe.md](src/cmd/serve/web/docs/iframe.md#serve-flags). The Bifrost admin credentials are required.

The server doesn't sign users in: it trusts the `X-Forwarded-Email` header of an authenticating reverse proxy, which must be the only thing that can reach it. We recommend [oauth2-proxy](https://oauth2-proxy.github.io/oauth2-proxy/), which works with Entra ID, Google, Keycloak and other providers; Spark's **Log out** button uses its sign-out path. Restrict who can sign in there, because Spark accepts any email the proxy sends. [DEPLOY.md](DEPLOY.md#6-sign-in-and-nginx) has a complete setup with nginx.

Local run without a proxy:

```bash
export SPARK_BIFROST_URL="https://bifrost.example.com"
export SPARK_BIFROST_ADMIN_USERNAME=...
export SPARK_BIFROST_ADMIN_PASSWORD=...
export SPARK_DEBUG_USER_EMAIL=you@example.com   # every request is this user
spark serve           # http://localhost:8080/iframe/debug
```

`/iframe/debug` is a host page with the chat embedded and an editor for the options of `createSparkFrame`, which start with a model and every MCP server in the config file (the frame's controller is `window.spark`).

```bash
curl http://localhost:8080/api/healthy/live
```

## Docs

- [AGENTS.md](AGENTS.md): project rules for coding agents.
- [.docs/rust.md](.docs/rust.md) and [.docs/web.md](.docs/web.md): architecture and conventions.
- [src/cmd/serve/web/docs/](src/cmd/serve/web/docs/README.md): docs for agents that use the server, served at `/docs/<name>.md`.

## License

[PolyForm Noncommercial 1.0.0](LICENSE.md): free for noncommercial use.

For commercial use, contact me to arrange something. Just something like $1 per user per month is fine to help support this project.