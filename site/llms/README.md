# Spark

Spark runs coding agents and wires them into automations. It does three things:

- **Runs agent CLIs (harnesses)**, such as `claude`, `codex`, `pi`, `opencode` or any [Agent Client Protocol](https://agentclientprotocol.com) agent, behind one HTTP API and web UI. Each run of an agent is a *task* (called a *prompt* in the API).
- **Calls model HTTP APIs directly**, such as Chat Completions, Responses or Messages, without starting an agent.
- **Runs workflows**: graphs of nodes started by a webhook or a cron schedule. A workflow can transform data with TypeScript, render prompts from templates, run agents and branch on results.

All configuration and workflows live as plain files in the Spark home directory (`$SPARK_HOME`). That directory is designed to be a git repository that people and agents edit directly.

## Documents

| Document | Read it to |
| --- | --- |
| [WORKFLOWS.md](./WORKFLOWS.md) | Write or edit workflows as files in `$SPARK_HOME`: the `workflow.yaml` format, every node type and how nodes connect, `config.yml` and how nodes use it, harnesses, the TypeScript runtime, and debugging a workflow. |
| [TESTING.md](./TESTING.md) | Validate a workflow while you build it: run a local workflow folder on a Spark server with `spark test`, with event fixtures, reading the output, and testing safely. |
| [API_REFERENCE.md](./API_REFERENCE.md) | Call the HTTP API directly: authenticate with an API token or a session, run agents and stream their output, manage workflows, workflow runs, skills, system prompts, users and the config. |

## Quick facts

- Binary: `spark`. Start the server with `spark serve`. It listens on `http://0.0.0.0:8088` unless you pass `--address` and `--port`. `SPARK_ROOT_PASSWORD` must be set.
- Home directory: `$SPARK_HOME`, or `--spark-home-dir`. It defaults to `~/.spark` and must contain `config.yml`.
- Web UI routes:
  - `/workflows/<workflow id>`: the workflow editor.
  - `/workflow-runs/<run id>`: a workflow run.
  - `/prompt/<task id>`: an agent task.
  - `/embed/workflows/<run id>`: an embeddable status view of a run.
- Install the latest Linux release:

  ```sh
  curl -L https://github.com/alshlabs/spark/releases/latest/download/spark-linux-amd64.tar.gz \
    | sudo tar -xzf - -C /usr/local/bin/ spark
  ```

  Upgrade in place with `spark upgrade`.
- Test a local workflow folder on a server with `spark test <dir>`; see [TESTING.md](./TESTING.md).
