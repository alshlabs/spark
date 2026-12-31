# CLI

`spark serve` runs the server; its flags are in [iframe.md](iframe.md#serve-flags).

## `spark upgrade`

Aliases: `up`, `u`. Replaces the running executable with the latest release of `github.com/alshlabs/spark`. A running server keeps the old version until it is restarted.

| Flag      | Effect                                                        |
| --------- | ------------------------------------------------------------- |
| `--check` | Prints whether a newer release exists, without installing it. |

- Downloads `spark-<os>-<arch>.tar.gz` (`linux`, `macos` or `windows`; `amd64` or `arm64`) and checks it against the SHA-256 digest GitHub publishes. There is no `macos-amd64` release.
- Needs access to `api.github.com` and `github.com`, and write permission on the executable and its directory.
- Refuses when a package manager installed it, and prints the command to run instead. A package marks this with a text file holding that command: `../share/spark/managed-by` from the executable's directory, or `managed-by` beside `spark.exe` on Windows. `--check` still works.
- Exit code `0`: upgraded, already up to date, or a development build (version `0.0.0-local`), which is never replaced. With `--check`, also `0` when an update exists. Any failure prints the error to stderr and exits `1`.
