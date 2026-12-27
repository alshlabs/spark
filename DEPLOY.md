# Deploying spark

An example deployment on one Linux server: systemd, nginx, Postgres and Bifrost. `example.com` names, addresses and ports are placeholders.

## 1. Build (dev machine, not the server)

The release build embeds `src/cmd/serve/web/` in the binary, so there is nothing else to copy.

```bash
rustup target add x86_64-unknown-linux-musl
cargo build --release --target x86_64-unknown-linux-musl
```

Copy `target/x86_64-unknown-linux-musl/release/spark` to the server as `/usr/local/bin/spark.new`.

## 2. Install the binary (server)

```bash
chmod 0755 /usr/local/bin/spark.new
mv /usr/local/bin/spark.new /usr/local/bin/spark    # atomic swap
spark --version
```

To move an installed release build to the latest GitHub release later, run `spark upgrade && systemctl restart spark` as root. Local builds, like the one from step 1, can't upgrade themselves unless built with a release version.

## 3. Environment file

Create `/etc/spark/env` with directory mode 0700 and file mode 0600, owned by root. Use plain `NAME=value` lines without `export`.

```bash
SPARK_BIFROST_ADMIN_USERNAME=...
SPARK_BIFROST_ADMIN_PASSWORD=...
SPARK_BIFROST_URL=https://bifrost.example.com   # or http://localhost:5050, see below
# Optional (defaults shown):
# SPARK_MCP_CLIENTS=   # what host pages may select with mcpServers
# SPARK_MAX_TOOL_ROUNDS=10
# SPARK_MAX_TOOL_RESULT_CHARS=20000
# SPARK_HISTORY_TTL_DAYS=30
```

The unit below allows only loopback and private network addresses. If Bifrost's name points elsewhere but it runs on this host, use `http://localhost:5050`.

`/etc/spark/config.yml` (root, 0600; it can hold keys) holds the MCP servers (`mcp_servers`; without it there are no tools). The unit needs the file. It also holds the models the chat offers (`model_config`; without it the menu is empty) and the names in Settings → Usage (`model_reporting_mappings`; without it all usage is "Other"). The format is in [config.example.yml](config.example.yml).

The database URL and password file are set in the unit (below), not here.

Don't set `SPARK_DEBUG_USER_EMAIL` in production: it treats every request as that user. All flags are listed in [docs/iframe.md](src/cmd/serve/web/docs/iframe.md#serve-flags).

## 4. Database

Saved chats go to their own Postgres database. As `postgres` (`sudo -u postgres psql`), with a generated password that is never printed:

```sql
CREATE ROLE spark LOGIN PASSWORD '…';
CREATE DATABASE spark OWNER spark;
REVOKE CONNECT, TEMP ON DATABASE spark FROM PUBLIC;  -- new databases let every role connect
```

Store the password in `/etc/spark/pg-password` (root, 0600). spark creates its tables at startup. Back it up with `pg_dump -Fc spark`.

The tokens users add for MCP servers with `needs` (e.g. GitHub) are encrypted in that database with a key kept outside it. Create it once:

```bash
(umask 077; openssl rand -base64 32 > /etc/spark/token-key)
```

Back the key up apart from the database dumps: together they reveal the tokens. If it is lost or replaced, users have to add their tokens again. Without it the app doesn't start if a server has `needs`.

## 5. systemd unit

`/etc/systemd/system/spark.service`:

```ini
[Unit]
Description=Spark (web GUI for LLMs, backed by Bifrost)
After=network-online.target bifrost.service postgresql.service
Wants=network-online.target

[Service]
ExecStart=/usr/local/bin/spark serve --address 127.0.0.1 --port 8792
EnvironmentFile=/etc/spark/env
Environment=SPARK_DATABASE_URL=postgres://spark@127.0.0.1:5432/spark
Environment=SPARK_DATABASE_PASSWORD_FILE=%d/pg-password
LoadCredential=pg-password:/etc/spark/pg-password
Environment=SPARK_TOKEN_KEY_FILE=%d/token-key
LoadCredential=token-key:/etc/spark/token-key
Environment=SPARK_CONFIG_FILE=%d/config.yml
LoadCredential=config.yml:/etc/spark/config.yml
DynamicUser=yes
NoNewPrivileges=yes
ProtectSystem=strict
ProtectHome=yes
PrivateTmp=yes
PrivateDevices=yes
CapabilityBoundingSet=
RestrictAddressFamilies=AF_INET AF_INET6
# localhost: Bifrost and Postgres. 10.0.0.0/8: the private network, for DNS and MCP servers.
IPAddressAllow=localhost 10.0.0.0/8
IPAddressDeny=any
MemoryMax=256M
Restart=on-failure
RestartSec=2

[Install]
WantedBy=multi-user.target
```

```bash
systemd-analyze verify /etc/systemd/system/spark.service
systemctl daemon-reload
systemctl enable --now spark
```

## 6. Sign-in and nginx

Spark trusts the `X-Forwarded-Email` header, so nginx must be the only thing that can reach port 8792, and must set the header itself on every path. Here [oauth2-proxy](https://oauth2-proxy.github.io/oauth2-proxy/) signs users in on `127.0.0.1:4180`. It needs `--reverse-proxy --set-xauthrequest`, a provider (for Entra ID: `--provider=entra-id --oidc-issuer-url=https://login.microsoftonline.com/<tenant-id>/v2.0`), its client ID and secret, a cookie secret and `--email-domain=example.com`. Spark accepts any email the proxy sends and creates a Bifrost key for it, so the proxy must restrict who can sign in. The provider's redirect URL is `https://chat.example.com/oauth2/callback`.

```nginx
server {
    listen 443 ssl;
    http2 on;
    server_name chat.example.com;
    # ssl_certificate …

    client_max_body_size 16m;
    proxy_buffering off;
    proxy_read_timeout 600s;

    auth_request /oauth2/auth;
    auth_request_set $email $upstream_http_x_auth_request_email;
    # A location with its own proxy_set_header inherits none of these.
    proxy_set_header Host $host;
    proxy_set_header X-Forwarded-Proto $scheme;
    proxy_set_header X-Forwarded-Email $email;

    location / {
        error_page 401 = @signin;
        proxy_pass http://127.0.0.1:8792;
    }
    location /api/ {    # the page handles a 401 itself
        proxy_pass http://127.0.0.1:8792;
    }
    # The embedded chat (/iframe). The page, its scripts and its config load
    # without a session, or its "Sign in" button could never appear.
    location /iframe/ {
        auth_request off;
        proxy_pass http://127.0.0.1:8792;
    }
    location = /iframe/api/config {
        auth_request off;
        proxy_pass http://127.0.0.1:8792;
    }
    location /iframe/api/ {    # the frame handles a 401 itself
        proxy_pass http://127.0.0.1:8792;
    }
    location = /iframe/signed-in.html {
        error_page 401 = @signin;
        proxy_pass http://127.0.0.1:8792;
    }
    location @signin {
        return 302 /oauth2/start?rd=$scheme://$host$request_uri;
    }
    location /oauth2/ {
        auth_request off;
        proxy_pass http://127.0.0.1:4180;
    }
    location = /oauth2/auth {
        internal;
        auth_request off;
        proxy_pass http://127.0.0.1:4180;
        proxy_pass_request_body off;
        proxy_set_header Host $host;
        proxy_set_header X-Forwarded-Proto $scheme;
        proxy_set_header Content-Length "";
    }
}
```

With `auth_request off`, `$email` is empty, so nginx drops any `X-Forwarded-Email` the client sent.

Chat replies stream as server-sent events, so keep buffering off.

Messages with images are up to 16 MiB, and nginx refuses bodies over 1 MiB by default (`413`). Set `client_max_body_size 16m;` for `chat.example.com`, and at least that for `bifrost.example.com`, which gets the chat's newest 6 images with every model call.

The chat at `/` keeps one stream open per tab (`GET /api/events`), so its `server` block needs `http2 on;`: over HTTP/1.1, about six open tabs block every further request.

## 7. Check

```bash
systemctl status spark --no-pager
journalctl -u spark -n 50 --no-pager                       # startup line + one access-log line per request
curl -fsS http://127.0.0.1:8792/api/healthy/live                # {"status":"healthy"}
curl -fsS -o /dev/null -w '%{http_code}\n' http://127.0.0.1:8792/iframe/   # 200
curl -sS http://127.0.0.1:8792/iframe/api/me                    # 401 "not signed in" without X-Forwarded-Email
```

Then open `https://chat.example.com/`: it should ask you to sign in, then show your name. Check that the header can't be forged; neither of these may return an email:

```bash
curl -sS -H 'X-Forwarded-Email: you@example.com' https://chat.example.com/api/me
curl -sS -H 'X-Forwarded-Email: you@example.com' https://chat.example.com/iframe/api/me
```

## Host pages

- **List each site that embeds the chat** in `/etc/spark/config.yml` under `iframe.allowed_origins` (e.g. `https://wiki.example.com`) and restart spark. Other sites can't show the chat.
- **Host pages must be on the same site as the chat:** the same registrable domain, both over https. Keep the sign-in cookie on `chat.example.com`: don't set `--cookie-domain` or `SameSite=None`. Host apps need no nginx change; one that sends a Content-Security-Policy must allow `https://chat.example.com` in `script-src` and `frame-src`. Don't add `X-Frame-Options` on the chat server.
- **`historyKey` is required.** It chooses which chat history a page shows. Chats saved by releases without it have the page's bare host as their key (e.g. `wiki.example.com`).
- **`availableModels` is required.** A host page that calls `createSparkFrame` without at least one valid model gets a disabled composer and a console warning.
- Embedding is described in [docs/iframe-integration.md](src/cmd/serve/web/docs/iframe-integration.md).
