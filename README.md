# Spark

### Build software factories from coding agents

- **Run any coding agent** (`claude`, `codex`, `pi`, `opencode` or any ACP agent) from a web UI or an HTTP API.
- **Automate with workflows:** connect agents, TypeScript and templates into graphs that start from webhooks, a cron schedule or other workflows.
- **Keep it all in git:** config and workflows are plain files that people and agents edit together.

![Spark workflow editor](./.github/screenshot.b8f099f3.png)

## Agent Docs

[Point your agent here to get it to build your workflows for you](https://alshlabs.github.io/spark/)

## Install

Spark is a single binary. No dependencies or complicated install. Just download and run.

```bash
curl -L https://github.com/alshlabs/spark/releases/latest/download/spark-linux-amd64.tar.gz | sudo tar -xzf - -C /usr/local/bin/ spark

export SPARK_ROOT_PASSWORD="$(openssl rand -hex 16)"
echo "$SPARK_ROOT_PASSWORD"   # log in to the web UI with this
spark serve     # http://localhost:8088
spark upgrade   # install the latest release
```

## Configure

Spark reads `$SPARK_HOME/config.yml` (default `~/.spark`):

```yaml
harnesses:
  - name: claude
    kind: claude
    bin: /usr/local/bin/claude

model_apis:
  - name: deepseek
    api: chat-completions # chat-completions | responses | messages
    base_url: https://api.deepseek.com/v1
    api_key: "${env.DEEPSEEK_TOKEN}"
```

`${env.NAME}` reads an environment variable. Use it for secrets: the Settings page shows the config as written.

Spark stores runs, users and other runtime data in SQLite, at `$SPARK_HOME/data.db`, by default. To use Postgres, set `SPARK_DATABASE_URL`:

```bash
export SPARK_DATABASE_URL="postgres://spark:password@db.example.com:5432/spark?sslmode=verify-full"
```

`sslmode=verify-full` encrypts the connection and checks the server's certificate. Leave it out for a local database without TLS.

## Docs

- [Agent docs](site/llms/README.md): how to build workflows, written for agents.
- [HTTP API](site/llms/API_REFERENCE.md) and [API examples](docs/testing.md).
