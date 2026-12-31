# Configuration

How to install, run and configure `spark serve`. Settings come from command-line flags, environment variables and one YAML config file. All of them are read at startup, so restart the server after a change.

## Contents

1. [Install and upgrade](#1-install-and-upgrade)
2. [Run locally](#2-run-locally)
3. [Sign-in](#3-sign-in)
4. [Bifrost](#4-bifrost)
5. [serve flags](#5-serve-flags)
6. [The config file](#6-the-config-file)
7. [Models](#7-models)
8. [MCP servers](#8-mcp-servers)
9. [Database and saved chats](#9-database-and-saved-chats)
10. [Checklist for a deployment](#10-checklist-for-a-deployment)

---

## 1. Install and upgrade

Releases are at `https://github.com/alshlabs/spark/releases`. Each asset holds one binary, `spark` (`spark.exe` on Windows):

| Asset | Platform |
| --- | --- |
| `spark-linux-amd64.tar.gz`, `spark-linux-arm64.tar.gz` | Linux, statically linked |
| `spark-macos-arm64.tar.gz` | macOS on Apple silicon. There is no Intel build. |
| `spark-windows-amd64.tar.gz`, `spark-windows-arm64.tar.gz` | Windows |

```sh
curl -L https://github.com/alshlabs/spark/releases/latest/download/spark-linux-amd64.tar.gz \
  | sudo tar -xzf - -C /usr/local/bin/ spark
```

`spark upgrade` (aliases `up` and `u`) replaces the running executable with the latest release. `spark upgrade --check` only reports whether there is one.

- It needs access to `api.github.com` and `github.com`, and write permission on the executable and its directory.
- A running server keeps the old version until you restart it.
- Development builds (version `0.0.0-local`) are never replaced.
- If a package manager installed `spark`, it changes nothing, prints the command to run instead and exits with `1`.
- It exits with `0` on success, when already up to date, and when `--check` finds an update. Any failure exits with `1`.

---

## 2. Run locally

Without a proxy, `SPARK_DEBUG_USER_EMAIL` makes every request that user. Never set it on a real server.

```sh
export SPARK_BIFROST_URL=https://bifrost.example.com
export SPARK_BIFROST_ADMIN_USERNAME=...
export SPARK_BIFROST_ADMIN_PASSWORD=...
export SPARK_DEBUG_USER_EMAIL=you@example.com
export SPARK_CONFIG_FILE=config.yml
export SPARK_DATABASE_URL='sqlite:./spark.db?mode=rwc'
spark serve
```

Then open `http://localhost:8080/`. The server doesn't read `.env` files itself.

From a checkout of the repository, `bin/spark serve` builds and runs the server.

To try out the embedded chat, open `/iframe/debug`.

---

## 3. Sign-in

The server doesn't sign users in. A reverse proxy does, and sends the user's email in `X-Forwarded-Email`. The server trims and lowercases it.

> **The header is trusted as it is.** Anyone who can reach the server directly can be any user.

The proxy must:

- **be the only thing that can reach the server.** The default address, `127.0.0.1`, helps with that;
- **replace any `X-Forwarded-Email` the client sent**, on every path;
- **restrict who can sign in.** Spark accepts any email address and creates a Bifrost key for it.

| Header | Result |
| --- | --- |
| One email address | The request is that user |
| Missing or empty | `401` |
| More than one, or not an email address | `403` |

If other pages embed the chat, the proxy must treat these paths differently:

| Path | Proxy behaviour |
| --- | --- |
| `/iframe/*` and `/iframe/api/config` | Let through without a session, so the chat can show its **Sign in** button |
| `/iframe/signed-in.html` | Require a session, and redirect to the login page without one |
| Other `/iframe/api/*`, and `/api/*` | Require a session, but answer `401` instead of redirecting |

The proxy must also:

- not buffer responses, because replies are streamed as server-sent events;
- accept bodies of 16 MiB, for messages with images;
- serve HTTP/2, because each open tab keeps a stream open.

[DEPLOY.md](https://github.com/alshlabs/spark/blob/main/DEPLOY.md) has a complete example with systemd, nginx, oauth2-proxy and Postgres.

---

## 4. Bifrost

Spark uses Bifrost at `--bifrost-url` for model calls and for its admin API.

- **Keys.** Each user chats with the virtual key whose name is their email, ignoring case. If there is none, Spark creates one that allows every provider and model.
- **Key errors.** Two keys with the same name, or a disabled key, give the user a `502` with an explanation.
- **Access.** Bifrost decides which models a key can use. Spark's `access` lists only decide which models the chat at `/` shows.
- **Levels.** A user's level is the name of the Bifrost team their key belongs to. Without a team it is `level-1`.

---

## 5. serve flags

| Flag | Environment variable | Default | Description |
| --- | --- | --- | --- |
| `--address` | | `127.0.0.1` | Address to listen on. |
| `--port` | | `8080` | Port to listen on. |
| `--bifrost-url` | `SPARK_BIFROST_URL` | `http://localhost:5050` | Bifrost's base URL. |
| `--bifrost-admin-username` | `SPARK_BIFROST_ADMIN_USERNAME` | required | Bifrost admin username. |
| `--bifrost-admin-password` | `SPARK_BIFROST_ADMIN_PASSWORD` | required | Bifrost admin password. Prefer the variable. |
| `--config-file` | `SPARK_CONFIG_FILE` | none | The [config file](#6-the-config-file). |
| `--max-tool-rounds` | `SPARK_MAX_TOOL_ROUNDS` | `10` | Most rounds of tool calls in one reply. |
| `--max-tool-result-chars` | `SPARK_MAX_TOOL_RESULT_CHARS` | `20000` | Tool results longer than this many bytes are cut. |
| `--database-url` | `SPARK_DATABASE_URL` | `sqlite::memory:` | The [database](#9-database-and-saved-chats). |
| `--database-password-file` | `SPARK_DATABASE_PASSWORD_FILE` | none | File holding the password to use in the database URL. |
| `--token-key-file` | `SPARK_TOKEN_KEY_FILE` | none | File holding the key that encrypts [values users save](#values-that-users-set). |
| `--history-ttl-days` | `SPARK_HISTORY_TTL_DAYS` | `30` | Days a chat is kept after its last reply. |
| `--debug-user-email` | `SPARK_DEBUG_USER_EMAIL` | none | Makes every request this user. Local testing only. |

---

## 6. The config file

Every key is optional. An unknown key or an invalid value stops the startup. The file can hold credentials, so make it readable only by the service.

```yaml
app:
  title: Spark                 # name in the browser tab, the sidebar and the installed app
  icon_path: icon.svg          # SVG or square PNG, relative to this file

iframe:
  allowed_origins:             # sites that may embed the chat
    - https://wiki.example.com
  name: Spark                  # name shown in the embedded chat

naming_model: deepseek-flash   # names new chats and summarizes tool calls

default_enabled_mcps:          # tools that are on for a user's first chat
  - web_search

model_config:                  # models offered at `/`
  - alias: DeepSeek Turbo
    model_id: deepseek-flash
    access: [level-1, level-2]

model_reporting_mappings:      # names in Settings → Usage
  - alias: DeepSeek Turbo
    models: [mistral/deepseek-v4-1-flash-1017]

mcp_servers:                   # servers whose tools the model can use
  web_search:
    type: http
    url: https://search.example.com/mcp
```

| Key | Without it |
| --- | --- |
| `app.title` | `Spark` |
| `app.icon_path` | Spark's own icon |
| `iframe.allowed_origins` | Only the chat server's own pages can embed the chat |
| `iframe.name` | `app.title` |
| `naming_model` | A chat is named after its first message, and tool calls get no summary |
| `default_enabled_mcps` | `web_search` and `wiki_read_only`, if they are in `mcp_servers` |
| `model_config` | The chat at `/` offers no models |
| `model_reporting_mappings` | All usage is reported as "Other" |
| `mcp_servers` | There are no MCP tools |

- **`iframe.allowed_origins`:** each entry is `http` or `https`, a host and an optional port. A path, a trailing `/` or a wildcard stops the startup, and so does an empty list.
- **`naming_model`:** runs with each user's own key, so choose a model everyone may use.
- **`default_enabled_mcps`:** only applies to the chat at `/`, until the user has a saved chat. After that, a new chat starts with the tools of their last one. `[]` means none.

The repository has a commented [config.example.yml](https://github.com/alshlabs/spark/blob/main/config.example.yml).

---

## 7. Models

### `model_config`

The models offered in the chat at `/`. Embedding pages choose their own models; for those, only `capabilities` matters here.

| Field | Required | Description |
| --- | --- | --- |
| `alias` | yes | The name to show. |
| `model_id` | yes | The model name sent to Bifrost. Unique in the list. |
| `access` | yes | The [levels](#4-bifrost) that see the model. Keep it in step with Bifrost's own rules. |
| `sort` | no | Position in the menu, lowest first. Models without one come last, by alias. |
| `reasoning_levels` | no | Levels to offer, lowest first. Sent as `reasoning_effort`. |
| `capabilities` | no | `[image]` lets people attach images, at `/` and in embedded chats. Every provider model behind the name must accept them. |
| `settings` | no | `temperature` and `top_p` to send with each message. |

### `model_reporting_mappings`

Groups provider models under one name in the usage report.

- `alias` is the name to show, and must be unique.
- `models` lists `<provider>/<model>` names as in Bifrost's logs, case-sensitive. Each may appear once in the whole file.
- When Bifrost starts to route a name to a new provider model, add that model and keep the old one, so past usage stays reported.

---

## 8. MCP servers

Each entry of `mcp_servers` is a server whose tools the model can use. The key is its name: 1 to 64 letters, digits or `_`.

```yaml
mcp_servers:
  wiki_read_only:
    type: http
    url: https://wiki.example.com/mcp
    headers:
      Authorization: Bearer ${env.WIKI_API_KEY}
  github:
    type: http
    url: https://api.githubcopilot.com/mcp/readonly
    needs:
      - key: GITHUB_TOKEN
    headers:
      Authorization: Bearer ${needs.GITHUB_TOKEN}
  gitea:
    type: http
    url: https://gitea.example.com/mcp
    needs:
      - key: GITEA_TOKEN
        default: ${env.GITEA_TOKEN}
    headers:
      Authorization: Bearer ${needs.GITEA_TOKEN}
```

| Field | Required | Description |
| --- | --- | --- |
| `type` | yes | `http` (streamable HTTP) is the only type. |
| `url` | yes | An `http` or `https` URL. |
| `headers` | no | Sent with every request. Values may contain [variables](#variables-in-headers). |
| `needs` | no | The [values that each user sets](#values-that-users-set), as `- key: NAME` with an optional `default`. |
| `name` | no | The name users see, such as `Team Wiki`. Without it, it is made from the key: `wiki_read_only` is shown as `Wiki Read Only`. |
| `allowed_users` | no | Emails of the [users who can use it](#who-can-use-a-server). Without it, everyone can. |
| `session` | no | `turn` (default) keeps one MCP session for a whole reply. `call` opens a new one for each tool call. A browser needs `turn`. |

- **Tools run without asking the user.** Prefer servers and credentials that can only read.
- The model sees each tool as `<server>-<tool>`.
- If a server can't be reached, the reply goes on without its tools and the model is told.

### Who can use a server

- Every user, or only those in the server's `allowed_users` if it has that field, at `/` and in embedded chats. Others can't use the server, and don't see it at `/`. Emails are case-insensitive, and `[]` means nobody.
- Embedded chats use only the servers the page asks for. `GET /iframe/api/config` lists the names of all servers without sign-in, including those with `allowed_users`.

### Variables in headers

| Variable | Value |
| --- | --- |
| `${env.NAME}` | An environment variable of the server. If it is unset or empty, the server doesn't start. |
| `${user.gateway_user_api_key}` | The user's own Bifrost key. Its receiver can spend as that user, so only send it to servers you trust as much as Bifrost. |
| `${needs.NAME}` | The user's own value for a name in `needs`, or else its `default`. |
| `${user.email}` | The email the user signs in to Spark with. If the server knows the user by another address, use a name in `needs` instead. |

Functions go inside `${...}`, in GitHub Actions' call style. Arguments are variables, quoted strings or calls. Names are case-sensitive, and there is no `+`.

| Function | Result |
| --- | --- |
| `base64(x)` | `x` in standard base64, with padding, over its UTF-8 bytes. Spark's own function. |
| `format('template', x, ...)` | `template` with `{0}`, `{1}`, … replaced by the arguments after it. `{{` and `}}` are literal braces. Surplus arguments are allowed. The template must be a quoted string, not a variable. |

A string is in single quotes, and `''` is a quote. Jira's basic auth takes the user's Spark email and their own token:

```yaml
    headers:
      Authorization: Basic ${base64(format('{0}:{1}', user.email, needs.JIRA_TOKEN))}
```

Any other `${...}` stops the startup.

### Values that users set

A server with `needs` can't be turned on until the user has set each value in Settings → Tools, unless the value has a `default`. Spark tries a value with the server before it saves it. Servers that need the same name share the value.

- Every name in `needs` must be used in a header of that server, and listed once.
- A `default` is a shared value that everyone uses until they set their own. Their own value always wins. A value the service rejects is not replaced by the default. The default holds text and `${env.NAME}` only, read when Spark starts. It can't be empty. The shared token must be read-only and see only what every user may see.
- Embedded chats use the same values, but can't ask for them. If one is missing and has no `default`, the reply goes on without the server's tools.
- Values are stored encrypted. The key comes from `--token-key-file`, which is required unless the database is the default in-memory one. Create it once, and back it up apart from the database:

  ```sh
  (umask 077; openssl rand -base64 32 > /etc/spark/token-key)
  ```

  If the key is lost or replaced, users have to set their values again.

---

## 9. Database and saved chats

| `--database-url` | Keeps chats |
| --- | --- |
| `sqlite::memory:` (default) | Until the server exits |
| `sqlite:./spark.db?mode=rwc` | In a file |
| `postgres://spark@127.0.0.1:5432/spark` | In Postgres |

- The server creates and upgrades its tables at startup, and doesn't start if it can't reach the database.
- Put a Postgres password in a file and pass `--database-password-file`, rather than writing it in the URL.
- A chat is saved after each completed reply, with its tool calls and their results. Failed replies aren't saved.
- A chat is deleted `--history-ttl-days` after its last completed reply. Pinned chats don't expire.

---

## 10. Checklist for a deployment

1. The server listens on an address that only the proxy can reach.
2. The proxy sets `X-Forwarded-Email` itself on every path, and restricts who can sign in.
3. `SPARK_DEBUG_USER_EMAIL` is not set.
4. `SPARK_DATABASE_URL` points to a file or Postgres.
5. `SPARK_TOKEN_KEY_FILE` is set if any MCP server has `needs`, and the key is backed up.
6. The config file, password file and token key are readable only by the service.
7. `iframe.allowed_origins` lists every site that embeds the chat.
8. The server answers:

   ```sh
   curl -fsS http://127.0.0.1:8080/api/healthy/live   # {"status":"healthy"}
   curl -sS http://127.0.0.1:8080/api/me              # not signed in
   ```

9. The header can't be forged from outside. This must not return an email:

   ```sh
   curl -sS -H 'X-Forwarded-Email: you@example.com' https://chat.example.com/api/me
   ```
