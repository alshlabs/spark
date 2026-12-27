# Spark

Spark is a web GUI for LLMs: a Rust web server with a web UI, shipped as a single binary. It does three things:

- **Serves a chat at `/`**, with saved chats, search, model and tool selection, image and text file attachments, charts, diagrams and usage reporting.
- **Serves an embeddable chat at `/iframe/`** (*Spark Chat*). Another web page adds it with a small script, chooses its models and theme, and can offer its own functions to the model as tools.
- **Connects the model to tools** on [MCP](https://modelcontextprotocol.io) servers listed in its config file.

Spark doesn't run models or sign users in. It depends on two other services:

- **[Bifrost](https://github.com/maximhq/bifrost)**, an LLM gateway, for every model call. Each user chats with their own Bifrost virtual key, which Spark finds by email or creates.
- **An authenticating reverse proxy** (such as nginx with oauth2-proxy), which sends the user's email in the `X-Forwarded-Email` header.

## Documents

| Document | Read it to |
| --- | --- |
| [CONFIGURATION.md](./CONFIGURATION.md) | Install, run and configure the server: sign-in, Bifrost, `serve` flags, the config file, models, MCP servers and the database. |
| [EMBEDDING.md](./EMBEDDING.md) | Put the chat in a web page: `createSparkFrame`, models, tools that run in the page, server tools and theming. |
| [API_REFERENCE.md](./API_REFERENCE.md) | Call the HTTP API directly: send messages and stream replies, manage saved chats, and read models, tools and usage. |

## Quick facts

- Binary: `spark`. Start the server with `spark serve`. It listens on `http://127.0.0.1:8080` unless you pass `--address` and `--port`.
- Required settings: `SPARK_BIFROST_ADMIN_USERNAME` and `SPARK_BIFROST_ADMIN_PASSWORD`. Bifrost is expected at `http://localhost:5050` unless you set `SPARK_BIFROST_URL`.
- Config file: YAML, given with `--config-file` or `SPARK_CONFIG_FILE`. Without it the server starts, but the chat at `/` offers no models and there are no MCP tools.
- Database: in-memory SQLite by default, so saved chats are lost on exit. Set `SPARK_DATABASE_URL` to a SQLite file or Postgres to keep them.
- **Security:** the server trusts `X-Forwarded-Email` from anyone who can reach it. Only the proxy may reach it.
- Web UI routes:
  - `/`: a new chat.
  - `/chats`: all saved chats.
  - `/chats/<chat id>`: one chat.
  - `(search)` and `(settings/<tab>)` after any of these paths open an overlay, such as `/(settings/tools)`. Tabs: `account`, `usage`, `tools`.
- Each server also serves the agent docs that match its version, at `/docs/README.md`.
- Install the latest Linux release:

  ```sh
  curl -L https://github.com/alshlabs/spark/releases/latest/download/spark-linux-amd64.tar.gz \
    | sudo tar -xzf - -C /usr/local/bin/ spark
  ```

  Upgrade in place with `spark upgrade`.
