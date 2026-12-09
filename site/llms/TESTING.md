# Testing workflows with `spark test`

`spark test` runs a workflow folder from your machine on a Spark server. It does not save the folder or push it anywhere. Use it to check every change while you build a workflow: edit the files, run `spark test`, read the log, and repeat.

```sh
spark test ./workflows/issue-mention-bot --event fixtures/comment.json
```

What the command does:

1. Packs the folder and the event into a tar.gz archive.
2. Uploads the archive to the server.
3. The server runs the workflow once, from one trigger.
4. Prints the run's URL, then each log line as the run writes it.
5. Exits when the run ends: `0` if it completed, non-zero otherwise.

For writing the workflow files themselves, see [WORKFLOWS.md](./WORKFLOWS.md).

## Contents

1. [Before you start](#1-before-you-start)
2. [Command reference](#2-command-reference)
3. [Events](#3-events)
4. [Output and exit codes](#4-output-and-exit-codes)
5. [What a test run sees](#5-what-a-test-run-sees)
6. [The iteration loop](#6-the-iteration-loop)
7. [Testing safely](#7-testing-safely)
8. [Troubleshooting](#8-troubleshooting)
9. [Limits](#9-limits)
10. [Without the CLI](#10-without-the-cli)

---

## 1. Before you start

- **The `spark` binary.** It is the same binary as the server. Run `spark test --help` to check you have a version with the command.
- **A server URL.** Use the address of the Spark server the workflow will run on, such as `https://spark.example.com` or `http://localhost:8088`. Test on the same server: it supplies the harnesses, model APIs and `config.yml` env the workflow uses.
- **An API token.**
  - Create one on the server's **Account** page (`<server>/account`), or with `POST /api/me/tokens`.
  - The token acts as its owner and needs the **Write** or **Admin** role.
  - The secret, `spark_` followed by 64 hex characters, is shown only once.
  - Never commit the token or print it in a log.
- **Set both in the environment** so you don't repeat them on every call:

  ```sh
  export SPARK_SERVER=https://spark.example.com
  export SPARK_TOKEN=spark_...
  ```

- **A workflow folder** that holds `workflow.yaml`, laid out as in [Workflow files in WORKFLOWS.md](./WORKFLOWS.md#2-workflow-files). It doesn't have to exist on the server yet.

---

## 2. Command reference

```text
spark test <DIR> [--server <URL>] [--token <TOKEN>] [--node <ID>] [--event <FILE>]
```

| Argument | Environment variable | Meaning |
| --- | --- | --- |
| `<DIR>` | | The workflow folder, the one that holds `workflow.yaml`. Its name doesn't matter. |
| `--server` | `SPARK_SERVER` | The server's base URL. Required. A trailing `/` is ignored. |
| `--token` | `SPARK_TOKEN` | The API token. Required. |
| `--node` | | The id of the `trigger_webhook` or `trigger_cron` node to start from. Can be left out when the workflow has exactly one trigger. |
| `--event` | | A JSON file holding the value the trigger outputs. Defaults to `{}`. |

Everything in `<DIR>` is uploaded, including subfolders, images and other binary files. Symlinks are uploaded as the files they point to. The upload doesn't skip `.git` or `node_modules`, so don't keep them inside the workflow folder.

---

## 3. Events

The trigger outputs the event exactly as it is in the file. The command doesn't wrap it or change it.

**Webhook triggers** expect the shape a real webhook call produces. See [`trigger_webhook` in WORKFLOWS.md](./WORKFLOWS.md#trigger_webhook-trigger-webhook) for details.

```json
{
  "method": "POST",
  "headers": { "content-type": "application/json", "x-gitea-event": "issue_comment" },
  "query": null,
  "body": { "action": "created", "comment": { "body": "@bot please fix the typo" } }
}
```

- Header names are lowercase.
- A real call never includes `authorization`, `cookie`, or any header whose name contains `token`, `secret`, `signature` or `key`, because the server removes them. Leave them out of test events too.
- `query` is the raw query string or `null`, not an object.

**Cron triggers** always output `{}`, so leave out `--event`.

**Keep event fixtures** in a folder of their own inside the workflow, such as `fixtures/`:

- Spark never touches folders it doesn't know about.
- They travel with the workflow in git.
- They are small enough to include in the upload.

One file per case you want to cover is a good pattern:

```text
workflows/issue-mention-bot/
├── workflow.yaml
├── typescript_simple/4.ts
└── fixtures/
    ├── mention.json          # should run the agent
    ├── no-mention.json       # should stop early
    └── bot-own-comment.json  # should be ignored
```

To capture a real event, add a `debug_log` node linked to the trigger's `on_event` output. Its log line holds the whole event.

---

## 4. Output and exit codes

The first line on stdout is the run's URL. Open it in a browser to see the graph and the agent tasks.

```text
https://spark.example.com/workflow-runs/0b9d6c1e-6a0f-4f5e-9d61-3f7f3c2a1b4d
[node 4] info: {"action":"created","issue":12}
[node 4] info: parsed mention: fix the typo
[node 10] error: <why the node failed>
Error: run 0b9d6c1e-6a0f-4f5e-9d61-3f7f3c2a1b4d failed
```

- **Log lines:** `[node <id>] <level>: <value>`, or `[run] ...` for a line that isn't about one node.
  - `level` is `info` or `error`.
  - A string value is printed as it is; any other value is printed as one line of JSON.
  - The lines come from `debug_log` nodes, `console.log` (`info`) and `console.error` (`error`) in TypeScript, and the errors that end a run.
- **Agent output isn't printed.** For an `agent_harness` node, open the run URL and follow the link in the **Tasks** tab, or stream the task with `GET /api/prompts/:id`. To see the agent's final answer in the terminal, link its `response` output into a `debug_log` node.
- **Polling:** the command checks for new lines about once a second.

| Exit code | Meaning |
| --- | --- |
| `0` | The run completed. |
| non-zero | The run `failed` or was `cancelled`, the server refused the upload, or the server couldn't be reached. The last line, `Error: ...`, says which. |

Errors from the server read `Error: <status>: <message>`, for example `Error: 400 Bad Request: the workflow has several triggers: pass node`.

**Ctrl-C** asks the server to cancel the run. The command keeps printing until the run ends, then exits non-zero. A test run is never left running in the background because you stopped watching it.

---

## 5. What a test run sees

| | A test run | A saved workflow's run |
| --- | --- | --- |
| Files | The uploaded folder | `$SPARK_HOME/workflows/<id>/` on the server |
| Workflow id | `test-<run id>` | the folder name |
| `workflow.storage` | Its own, empty at the start, deleted at the end | The workflow's, kept across runs |
| `session.storage` | Its own | Its own |
| `config.yml` env, harnesses, model APIs | The server's real ones | The same |
| Trigger `enabled: false` | Ignored: the run still starts | Webhook returns 409; cron doesn't fire |
| Concurrency key | None: it never cancels or replaces another run | Per call |
| Run record and log | Kept, listed with the other runs | Kept |

More detail:

- **Imports:** they resolve against the uploaded files, the same way they will once the folder is saved in `$SPARK_HOME/workflows/<id>/`. Shared code in `typescript_library/` or similar folders works. See [Imports in WORKFLOWS.md](./WORKFLOWS.md#imports).
- **Location on the server:** the folder is unpacked into the run's workspace, `$SPARK_HOME/workspaces/<run id>/test-<run id>/`, next to `workdir/`.
  - Agents and `$` commands start in `workdir/`, so the workflow's own files are at `../test-<run id>/`.
  - Don't rely on that path. It doesn't exist once the workflow is saved.
- **Cleanup:** the uploaded files and the run's `workflow.storage` are deleted when the run ends, however it ends.
- **Run history:** the run stays in the server's history. Delete it with `DELETE /api/workflow-runs/:id` if you don't want to keep it.
- **Storage across runs:** test runs never see storage a saved workflow wrote. A workflow that depends on stored state can only set it up within the run.

---

## 6. The iteration loop

Follow this loop for every change. Each step catches a different kind of mistake.

1. **Type-check.** Run `npx -p typescript tsc -p .` in `$SPARK_HOME`. Types are removed at run time, so `tsc` is the only type check.
2. **Run each fixture that the change affects:**

   ```sh
   spark test ./workflows/issue-mention-bot --event workflows/issue-mention-bot/fixtures/mention.json
   ```

3. **Read the log, not just the exit code.**
   - A run that completes can still be wrong: a branch you expected to run may have been skipped.
   - Check that each node you expect appears in the log, with the values you expect.
4. **Fix and repeat** until every fixture behaves as intended.
5. **Commit and push.**
   - With git sync on, the server picks up the saved workflow within about 30 seconds.
   - The saved workflow's webhook URL comes from the editor; see [`trigger_webhook` in WORKFLOWS.md](./WORKFLOWS.md#trigger_webhook-trigger-webhook).

To make a run say more, while iterating:

- Link any output you want to check into a `debug_log` node.
- Call `console.log` in TypeScript nodes. Strings print as they are, so labelled lines such as `console.log("parsed mention:", mention)` are easy to find.
- Remove the noisy `debug_log` nodes before committing, or keep the ones that help whoever debugs the workflow next.

When a run fails:

- **Before any node ran:** it is a planning error, such as a bad link, an unknown field, harness or model API, or a missing `${NAME}`. The `[run] error` or `[node <id>] error` line names the problem.
- **During a node:** the error line names the node. For TypeScript, the log holds the stack trace under the name `node-<id>.ts`.

---

## 7. Testing safely

A test run is a real run. It uses the server's secrets, harnesses and model APIs, so it does whatever the workflow does: it posts comments, opens pull requests, sends messages and spends model tokens.

- **Point fixtures at test targets.** Use a sandbox repository, issue or channel, not production ones.
- **Add a dry-run switch** when the workflow has side effects you don't want while iterating. For example, read a flag from the event and stop before the side effect:

  ```ts
  export default async function (input: { body: { dry_run?: boolean } }) {
    if (input.body.dry_run) {
      console.log("dry run: not posting the comment")
      node.skip()
    }
    // ... post the comment
  }
  ```

  Then add `"dry_run": true` to the fixture's `body`. Real webhooks never send it.
- **Cancel runaway runs** with Ctrl-C, or with `POST /api/workflow-runs/:id/cancel` from elsewhere.
- **Never put secrets in fixtures or the workflow folder.** Secrets belong in the server's environment, referenced from `config.yml`. See [config.yml in WORKFLOWS.md](./WORKFLOWS.md#5-configyml-and-how-nodes-use-it).

---

## 8. Troubleshooting

| What you see | Cause and fix |
| --- | --- |
| `the following required arguments were not provided: --server` or `--token` | Set `SPARK_SERVER` and `SPARK_TOKEN`, or pass the flags. |
| `unable to pack <dir>` | The folder doesn't exist or can't be read, or a symlink in it points nowhere. |
| `401 Unauthorized: sign in to continue` | The token is wrong or was deleted. Create a new one. |
| `403 Forbidden: your role does not allow this` | The token's owner has only the Read role. Use a token whose owner has Write or Admin. |
| `400 Bad Request: archive has no workflow/workflow.yaml` | `<DIR>` isn't the workflow folder. Point it at the folder that holds `workflow.yaml`. |
| `400 Bad Request: the workflow has several triggers: pass node` | Pass `--node <trigger id>`. |
| `400 Bad Request: archive entry ... is not allowed` | Something in the upload isn't a plain file or folder. Pack the folder with `spark test`, not by hand. |
| `400 Bad Request: archive unpacks to more than ...` or `... more than 2000 entries` | The folder is too big. Remove build output, `node_modules` and large assets from it. |
| `404 Not Found: unknown trigger` | `--node` isn't the id of a trigger node in `workflow.yaml`. |
| `413 Payload Too Large` | The compressed folder is over 16 MiB. |
| `422 Unprocessable Entity: unable to decode .../workflow.yaml` | `workflow.yaml` doesn't parse, or has an unknown key. The message gives the line. |
| `404 Not Found: unknown workflow run <id>` while the run is going | A node cancelled the run silently, which deletes it. That is the workflow's own choice, not a failure of the command. |
| `503 Service Unavailable: server is shutting down` | Retry once the server is back. |
| A value import fails at run time but `tsc` passes | A value import in a node's own file resolves from the workflow folder at run time, but from the file's folder under `tsc`. See [Imports in WORKFLOWS.md](./WORKFLOWS.md#imports). |

---

## 9. Limits

| Limit | Value |
| --- | --- |
| Compressed upload | 16 MiB |
| Unpacked size, including the event | 64 MiB |
| Files and folders in the workflow | 2000 |
| Allowed entries | regular files and folders only |
| HTTP request timeout | 60 seconds per request; a run itself can take as long as it needs |

---

## 10. Without the CLI

`spark test` is a thin client over the HTTP API, so you can do the same with any HTTP client:

1. Upload with [`POST /api/workflow-runs`](./API_REFERENCE.md#post-apiworkflow-runs): the body is a tar.gz of `event.json` and `workflow/`.
2. Follow the run with [`GET /api/workflow-runs/:id?after=<seq>`](./API_REFERENCE.md#get-apiworkflow-runsid).
3. Cancel it with [`POST /api/workflow-runs/:id/cancel`](./API_REFERENCE.md#post-apiworkflow-runsidcancel).

```sh
mkdir -p /tmp/upload && cp -r ./workflows/issue-mention-bot /tmp/upload/workflow
cp fixtures/mention.json /tmp/upload/event.json
tar -czf - -C /tmp/upload event.json workflow | curl -X POST \
  -H "Authorization: Bearer $SPARK_TOKEN" -H "Content-Type: application/gzip" \
  --data-binary @- "$SPARK_SERVER/api/workflow-runs?node=1"
```
