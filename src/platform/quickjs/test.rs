use std::collections::HashMap;
use std::future::ready;
use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;
use serde_json::json;

use super::ImportRoot;
use super::QuickJsError;
use super::QuickjsBindings;
use super::execute;

const HEAP_LIMIT: usize = 256 * 1024 * 1024;

#[derive(Clone, Default)]
struct Recorder {
  stdout: Arc<Mutex<Vec<String>>>,
  stderr: Arc<Mutex<Vec<String>>>,
  workflow_storage: Arc<Mutex<HashMap<String, String>>>,
  session_storage: Arc<Mutex<HashMap<String, String>>>,
  claims: Arc<Mutex<Vec<String>>>,
  titles: Arc<Mutex<Vec<String>>>,
  /// How long `spark.concurrency.claim` waits, as for a previous run to stop.
  claim_wait: Duration,
  /// The directory relative imports resolve against, and the root they must stay inside.
  imports: Option<(PathBuf, PathBuf)>,
}

impl QuickjsBindings for Recorder {
  type Error = io::Error;

  fn console_log(
    &self,
    message: &str,
  ) {
    self.stdout.lock().push(message.to_owned());
  }

  fn console_error(
    &self,
    message: &str,
  ) {
    self.stderr.lock().push(message.to_owned());
  }

  fn storage_workflow_get_item(
    &self,
    key: String,
  ) -> impl Future<Output = Result<Option<String>, io::Error>> + Send {
    if key == "broken" {
      return ready(Err(io::Error::other("disk full")));
    }
    ready(Ok(self.workflow_storage.lock().get(&key).cloned()))
  }

  fn storage_workflow_set_item(
    &self,
    key: String,
    value: String,
  ) -> impl Future<Output = Result<(), io::Error>> + Send {
    self.workflow_storage.lock().insert(key, value);
    ready(Ok(()))
  }

  fn storage_workflow_remove_item(
    &self,
    key: String,
  ) -> impl Future<Output = Result<(), io::Error>> + Send {
    self.workflow_storage.lock().remove(&key);
    ready(Ok(()))
  }

  fn storage_workflow_clear(&self) -> impl Future<Output = Result<(), io::Error>> + Send {
    self.workflow_storage.lock().clear();
    ready(Ok(()))
  }

  fn storage_session_get_item(
    &self,
    key: String,
  ) -> impl Future<Output = Result<Option<String>, io::Error>> + Send {
    ready(Ok(self.session_storage.lock().get(&key).cloned()))
  }

  fn storage_session_set_item(
    &self,
    key: String,
    value: String,
  ) -> impl Future<Output = Result<(), io::Error>> + Send {
    self.session_storage.lock().insert(key, value);
    ready(Ok(()))
  }

  fn storage_session_remove_item(
    &self,
    key: String,
  ) -> impl Future<Output = Result<(), io::Error>> + Send {
    self.session_storage.lock().remove(&key);
    ready(Ok(()))
  }

  fn storage_session_clear(&self) -> impl Future<Output = Result<(), io::Error>> + Send {
    self.session_storage.lock().clear();
    ready(Ok(()))
  }

  fn set_session_title(
    &self,
    title: String,
  ) -> impl Future<Output = Result<(), io::Error>> + Send {
    self.titles.lock().push(title);
    ready(Ok(()))
  }

  fn workflow_run_id(&self) -> &'static str {
    "run-1"
  }

  fn workflow_id(&self) -> &'static str {
    "workflow-1"
  }

  fn public_url(&self) -> Option<&str> {
    Some("https://spark.example.com")
  }

  fn cancel_workflow_run(
    &self,
    id: String,
  ) -> impl Future<Output = bool> + Send {
    ready(id == "run-2")
  }

  fn claim_concurrency_key(
    &self,
    key: String,
  ) -> impl Future<Output = Result<(), String>> + Send {
    let refused = key == "refused";
    self.claims.lock().push(key);
    let wait = tokio::time::sleep(self.claim_wait);
    async move {
      wait.await;
      if refused {
        return Err("claim refused".to_owned());
      }
      Ok(())
    }
  }

  fn workflow_env_get(
    &self,
    key: &str,
  ) -> Option<String> {
    match key {
      "token" => Some("secret".to_owned()),
      "id" => Some("42".to_owned()),
      "list" => Some("[1,2]".to_owned()),
      _ => None,
    }
  }

  fn shell_command(
    &self,
    program: &str,
  ) -> tokio::process::Command {
    let mut command = tokio::process::Command::new(program);
    command.current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/src"));
    command
  }

  fn import_root(&self) -> Option<ImportRoot<'_>> {
    self
      .imports
      .as_ref()
      .map(|(dir, root)| ImportRoot { dir, root })
  }
}

#[tokio::test]
async fn reads_session_workflow_run_id() {
  let code = "export default () => session.workflow_run_id";
  let output = execute(
    code,
    "test",
    &Recorder::default(),
    &json!(null),
    None,
    HEAP_LIMIT,
  )
  .await;
  assert_eq!(output.ok(), Some(json!("run-1")));
}

#[tokio::test]
async fn reads_workflow_id_and_spark_public_url() {
  let code = "export default () => [
    workflow.workflow_id,
    spark.public_url,
    Object.isFrozen(spark),
  ]";
  let output = execute(
    code,
    "test",
    &Recorder::default(),
    &json!(null),
    None,
    HEAP_LIMIT,
  )
  .await;
  assert_eq!(
    output.ok(),
    Some(json!(["workflow-1", "https://spark.example.com", true]))
  );
}

#[tokio::test]
async fn cancels_another_workflow_run() {
  let code = r#"export default async () => [
    await spark.cancelWorkflowRun("run-2"),
    await spark.cancelWorkflowRun("run-3"),
  ]"#;
  let output = execute(
    code,
    "test",
    &Recorder::default(),
    &json!(null),
    None,
    HEAP_LIMIT,
  )
  .await;
  assert_eq!(output.ok(), Some(json!([true, false])));
}

#[tokio::test]
async fn a_refused_claim_throws_its_error() {
  let code = r#"export default async () => {
    try { await spark.concurrency.claim("refused"); } catch (error) { return error.message; }
  }"#;
  let output = execute(
    code,
    "test",
    &Recorder::default(),
    &json!(null),
    None,
    HEAP_LIMIT,
  )
  .await;
  assert_eq!(output.ok(), Some(json!("claim refused")));
}

#[tokio::test]
async fn claims_concurrency_keys_as_text() {
  let code = r#"export default async () => [
    await spark.concurrency.claim("pr-1"),
    await spark.concurrency.claim(42),
  ]"#;
  let bindings = Recorder::default();
  let output = execute(code, "test", &bindings, &json!(null), None, HEAP_LIMIT).await;
  assert_eq!(output.ok(), Some(json!([null, null])));
  assert_eq!(*bindings.claims.lock(), vec!["pr-1", "42"]);
}

#[tokio::test]
async fn rejects_cancelling_its_own_workflow_run() {
  let code = r#"export default () => spark.cancelWorkflowRun("run-1")"#;
  let output = execute(
    code,
    "test",
    &Recorder::default(),
    &json!(null),
    None,
    HEAP_LIMIT,
  )
  .await;
  assert!(
    matches!(&output, Err(QuickJsError::Exception { message, .. }) if message.contains("session.cancel()")),
    "{output:?}"
  );
}

#[tokio::test]
async fn reads_workflow_env() {
  let code = r#"export default async () => [
    await workflow.env.getString("token"),
    await workflow.env.getInt("id"),
    await workflow.env.getJSON("list"),
    await workflow.env.getString("missing"),
    "setString" in workflow.env,
  ]"#;
  let output = execute(
    code,
    "test",
    &Recorder::default(),
    &json!(null),
    None,
    HEAP_LIMIT,
  )
  .await;
  assert_eq!(
    output.ok(),
    Some(json!(["secret", 42, [1, 2], null, false]))
  );
}

#[tokio::test]
async fn returns_the_default_export_result_for_the_input() {
  let code = "export default (input) => ({ doubled: input.n * 2 })";
  let output = execute(
    code,
    "test",
    &Recorder::default(),
    &json!({ "n": 21 }),
    None,
    HEAP_LIMIT,
  )
  .await;
  assert_eq!(output.ok(), Some(json!({ "doubled": 42 })));
}

#[tokio::test]
async fn awaits_an_async_default_export() {
  let code = "export default async (input) => { await null; return input; }";
  let output = execute(
    code,
    "test",
    &Recorder::default(),
    &json!("hello"),
    None,
    HEAP_LIMIT,
  )
  .await;
  assert_eq!(output.ok(), Some(json!("hello")));
}

#[tokio::test]
async fn returns_null_for_undefined() {
  let code = "export default () => { console.log('a', { b: 1 }); console.error('c'); }";
  let output = execute(
    code,
    "test",
    &Recorder::default(),
    &json!(null),
    None,
    HEAP_LIMIT,
  )
  .await;
  assert_eq!(output.ok(), Some(json!(null)));
}

#[tokio::test]
async fn reports_a_thrown_error() {
  let code = "export default async () => { throw new Error('boom'); }";
  let output = execute(
    code,
    "test",
    &Recorder::default(),
    &json!(null),
    None,
    HEAP_LIMIT,
  )
  .await;
  assert!(matches!(output, Err(QuickJsError::Exception { message, .. }) if message == "boom"));
}

#[tokio::test]
async fn reports_a_thrown_non_error_value() {
  let code = "export default () => { throw 'boom'; }";
  let output = execute(
    code,
    "test",
    &Recorder::default(),
    &json!(null),
    None,
    HEAP_LIMIT,
  )
  .await;
  assert!(matches!(output, Err(QuickJsError::Exception { message, .. }) if message == "boom"));
}

#[tokio::test]
async fn reports_a_syntax_error() {
  let output = execute(
    "export default (",
    "test",
    &Recorder::default(),
    &json!(null),
    None,
    HEAP_LIMIT,
  )
  .await;
  assert!(matches!(output, Err(QuickJsError::TypeScript(message)) if message.contains("test")));
}

#[tokio::test]
async fn runs_typescript() {
  let code = "interface Input { n: number }\nexport default (input: Input): number => input.n * 2;";
  let output = execute(
    code,
    "test",
    &Recorder::default(),
    &json!({ "n": 21 }),
    None,
    HEAP_LIMIT,
  )
  .await;
  assert_eq!(output.ok(), Some(json!(42)));
}

#[tokio::test]
async fn reports_a_skip_even_when_the_script_catches_it() {
  let code = "export default () => { try { node.skip(); } catch {} return 1; }";
  let output = execute(
    code,
    "test",
    &Recorder::default(),
    &json!(null),
    None,
    HEAP_LIMIT,
  )
  .await;
  assert!(matches!(output, Err(QuickJsError::Skipped)));
}

#[tokio::test]
async fn reports_a_cancel_even_when_the_script_catches_it() {
  let code = "export default () => { try { session.cancel(); } catch {} return 1; }";
  let output = execute(
    code,
    "test",
    &Recorder::default(),
    &json!(null),
    None,
    HEAP_LIMIT,
  )
  .await;
  assert!(matches!(
    output,
    Err(QuickJsError::Cancelled { silent: false })
  ));
}

#[tokio::test]
async fn reports_a_silent_cancel() {
  let code = "export default () => session.cancel({ silent: true })";
  let output = execute(
    code,
    "test",
    &Recorder::default(),
    &json!(null),
    None,
    HEAP_LIMIT,
  )
  .await;
  assert!(matches!(
    output,
    Err(QuickJsError::Cancelled { silent: true })
  ));
}

#[tokio::test]
async fn stops_a_busy_script_at_the_timeout() {
  let code = "export default () => { try { while (true) {} } catch {} return 'escaped'; }";
  let output = execute(
    code,
    "test",
    &Recorder::default(),
    &json!(null),
    Some(Duration::from_millis(50)),
    HEAP_LIMIT,
  )
  .await;
  assert!(matches!(output, Err(QuickJsError::Timeout)));
}

#[tokio::test]
async fn stops_a_waiting_script_at_the_timeout() {
  let code = "export default () => new Promise(() => {})";
  let output = execute(
    code,
    "test",
    &Recorder::default(),
    &json!(null),
    Some(Duration::from_millis(50)),
    HEAP_LIMIT,
  )
  .await;
  assert!(matches!(output, Err(QuickJsError::Timeout)));
}

#[tokio::test]
async fn does_not_count_waiting_for_a_claim_against_the_timeout() {
  let code =
    r#"export default async () => { await spark.concurrency.claim("pr-1"); return "claimed"; }"#;
  let bindings = Recorder {
    claim_wait: Duration::from_millis(150),
    ..Recorder::default()
  };
  let output = execute(
    code,
    "test",
    &bindings,
    &json!(null),
    Some(Duration::from_millis(50)),
    HEAP_LIMIT,
  )
  .await;
  assert_eq!(output.ok(), Some(json!("claimed")));
}

#[tokio::test]
async fn stops_a_script_at_the_timeout_after_a_claim() {
  let code = r#"export default async () => { await spark.concurrency.claim("pr-1"); await new Promise(() => {}); }"#;
  let bindings = Recorder {
    claim_wait: Duration::from_millis(20),
    ..Recorder::default()
  };
  let output = execute(
    code,
    "test",
    &bindings,
    &json!(null),
    Some(Duration::from_millis(50)),
    HEAP_LIMIT,
  )
  .await;
  assert!(matches!(output, Err(QuickJsError::Timeout)));
}

#[tokio::test]
async fn sends_console_output_to_the_bindings() {
  let code = "export default () => { console.log('a', { b: 1 }); console.info(2); console.warn('c'); console.error('d'); }";
  let recorder = Recorder::default();
  let output = execute(code, "test", &recorder, &json!(null), None, HEAP_LIMIT).await;
  assert!(output.is_ok());
  assert_eq!(*recorder.stdout.lock(), ["a {\n  \"b\": 1\n}", "2"]);
  assert_eq!(*recorder.stderr.lock(), ["c", "d"]);
}

#[tokio::test]
async fn sends_workflow_storage_calls_to_the_bindings() {
  let code = r"export default async () => {
    await workflow.storage.setString('a', '1');
    await workflow.storage.setString('b', 'two');
    await workflow.storage.setString('c', 'three');
    const read = [await workflow.storage.getString('a'), await workflow.storage.getString('missing')];
    await workflow.storage.removeItem('b');
    const removed = await workflow.storage.getString('b');
    await workflow.storage.clear();
    return { read, removed, cleared: await workflow.storage.getString('c') };
  }";
  let output = execute(
    code,
    "test",
    &Recorder::default(),
    &json!(null),
    None,
    HEAP_LIMIT,
  )
  .await;
  assert_eq!(
    output.ok(),
    Some(json!({ "read": ["1", null], "removed": null, "cleared": null }))
  );
}

#[tokio::test]
async fn sends_storage_session_calls_to_the_bindings() {
  let code = r"export default async () => {
    await session.storage.setString('a', '1');
    await session.storage.setString('b', 'two');
    await session.storage.setString('c', 'three');
    const read = [await session.storage.getString('a'), await session.storage.getString('missing')];
    await session.storage.removeItem('b');
    const removed = await session.storage.getString('b');
    await session.storage.clear();
    return { read, removed, cleared: await session.storage.getString('c') };
  }";
  let output = execute(
    code,
    "test",
    &Recorder::default(),
    &json!(null),
    None,
    HEAP_LIMIT,
  )
  .await;
  assert_eq!(
    output.ok(),
    Some(json!({ "read": ["1", null], "removed": null, "cleared": null }))
  );
}

#[tokio::test]
async fn sends_a_trimmed_session_title_to_the_bindings() {
  let code = "export default async () => { await session.setTitle('  Issue #42 '); return 1; }";
  let bindings = Recorder::default();
  let output = execute(code, "test", &bindings, &json!(null), None, HEAP_LIMIT).await;
  assert_eq!(output.ok(), Some(json!(1)));
  assert_eq!(*bindings.titles.lock(), ["Issue #42"]);
}

#[tokio::test]
async fn rejects_an_empty_session_title() {
  let code = r"export default async () => {
    try {
      await session.setTitle('   ');
    } catch (error) {
      return error instanceof TypeError;
    }
  }";
  let bindings = Recorder::default();
  let output = execute(code, "test", &bindings, &json!(null), None, HEAP_LIMIT).await;
  assert_eq!(output.ok(), Some(json!(true)));
  assert!(bindings.titles.lock().is_empty());
}

#[tokio::test]
async fn rejects_storage_calls_the_bindings_fail() {
  let code = r"export default async () => {
    try {
      await workflow.storage.getString('broken');
    } catch (error) {
      return error.message;
    }
  }";
  let output = execute(
    code,
    "test",
    &Recorder::default(),
    &json!(null),
    None,
    HEAP_LIMIT,
  )
  .await;
  assert_eq!(output.ok(), Some(json!("disk full")));
}

#[tokio::test]
async fn converts_storage_items_to_and_from_their_types() {
  let code = r"export default async () => {
    const run = session.storage;
    await run.setInt('int', 42);
    await run.setFloat('float', 1.5);
    await run.setJSON('json', { a: [1, null] });
    await run.setString('text', 'hello');
    const read = [
      await run.getInt('int'),
      await run.getFloat('float'),
      await run.getFloat('int'),
      await run.getJSON('json'),
      await run.getString('int'),
      await run.getInt('missing'),
      await run.getJSON('missing'),
    ];
    const errors = [];
    for (const attempt of [
      () => run.getInt('float'),
      () => run.getFloat('text'),
      () => run.getJSON('text'),
      () => run.setInt('x', 1.5),
      () => run.setFloat('x', Infinity),
      () => run.setString('x', 1),
      () => run.setJSON('x', undefined),
    ]) {
      try {
        await attempt();
        errors.push(null);
      } catch (error) {
        errors.push(error.name);
      }
    }
    return { read, errors, untouched: await run.getString('x') };
  }";
  let output = execute(
    code,
    "test",
    &Recorder::default(),
    &json!(null),
    None,
    HEAP_LIMIT,
  )
  .await;
  assert_eq!(
    output.ok(),
    Some(json!({
      "read": [42, 1.5, 42, { "a": [1, null] }, "42", null, null],
      "errors": ["TypeError", "TypeError", "SyntaxError", "TypeError", "TypeError", "TypeError", "TypeError"],
      "untouched": null,
    }))
  );
}

/// Answers one HTTP request on a local port with `status`, `extra` headers and the request it got
/// as the body. Returns the server's base URL.
async fn serve_once(
  status: &'static str,
  extra: &'static str,
) -> (String, tokio::task::JoinHandle<String>) {
  use tokio::io::AsyncReadExt;
  use tokio::io::AsyncWriteExt;

  let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
  let url = format!("http://{}", listener.local_addr().unwrap());
  let server = tokio::spawn(async move {
    let (mut stream, _) = listener.accept().await.unwrap();
    let mut request = Vec::new();
    let mut buffer = [0; 4096];
    loop {
      let read = stream.read(&mut buffer).await.unwrap();
      request.extend_from_slice(&buffer[..read]);
      let text = String::from_utf8_lossy(&request).into_owned();
      if let Some((head, body)) = text.split_once("\r\n\r\n") {
        let length = head
          .lines()
          .find_map(|line| {
            line
              .to_lowercase()
              .strip_prefix("content-length: ")
              .map(str::to_owned)
          })
          .map_or(0, |length| length.parse().unwrap());
        if body.len() >= length {
          break;
        }
      }
    }
    let request = String::from_utf8(request).unwrap();
    let response = format!(
      "HTTP/1.1 {status}\r\n{extra}content-length: {}\r\nconnection: close\r\n\r\n{request}",
      request.len()
    );
    stream.write_all(response.as_bytes()).await.unwrap();
    request
  });
  (url, server)
}

#[tokio::test]
async fn fetch_sends_the_request_and_reads_the_response() {
  let (url, server) = serve_once("201 Created", "x-reply: a\r\nx-reply: b\r\n").await;
  let code = r#"export default async (url) => {
    const headers = new Headers({ "X-Test": "1" });
    headers.append("x-test", "2");
    const response = await fetch(url + "/path", { method: "post", headers, body: "hello" });
    const text = await response.text();
    const reread = await response.json().catch((error) => error.constructor.name);
    return {
      status: response.status,
      ok: response.ok,
      statusText: response.statusText,
      reply: response.headers.get("X-Reply"),
      redirected: response.redirected,
      bodyUsed: response.bodyUsed,
      reread,
      starts: text.startsWith("POST /path HTTP/1.1"),
      ends: text.endsWith("\r\n\r\nhello"),
    };
  }"#;
  let output = execute(
    code,
    "test",
    &Recorder::default(),
    &json!(url),
    None,
    HEAP_LIMIT,
  )
  .await;
  assert_eq!(
    output.ok(),
    Some(json!({
      "status": 201,
      "ok": true,
      "statusText": "Created",
      "reply": "a, b",
      "redirected": false,
      "bodyUsed": true,
      "reread": "TypeError",
      "starts": true,
      "ends": true,
    }))
  );
  assert!(server.await.unwrap().contains("x-test: 1, 2\r\n"));
}

#[tokio::test]
async fn fetch_reads_bytes_and_resolves_an_http_error_status() {
  let (url, server) = serve_once("404 Not Found", "").await;
  let code = r#"export default async (url) => {
    const response = await fetch(url, { method: "PUT", body: new Uint8Array([104, 105]) });
    const bytes = new Uint8Array(await response.arrayBuffer());
    return [response.ok, response.status, String.fromCharCode(...bytes.slice(-2))];
  }"#;
  let output = execute(
    code,
    "test",
    &Recorder::default(),
    &json!(url),
    None,
    HEAP_LIMIT,
  )
  .await;
  assert_eq!(output.ok(), Some(json!([false, 404, "hi"])));
  server.await.unwrap();
}

#[tokio::test]
async fn fetch_rejects_a_redirect_with_redirect_error() {
  let (url, server) = serve_once("302 Found", "location: /elsewhere\r\n").await;
  let code = r#"export default async (url) => {
    try {
      await fetch(url, { redirect: "error" });
      return "resolved";
    } catch (error) {
      return [error.constructor.name, error.message];
    }
  }"#;
  let output = execute(
    code,
    "test",
    &Recorder::default(),
    &json!(url),
    None,
    HEAP_LIMIT,
  )
  .await;
  assert_eq!(
    output.ok(),
    Some(json!([
      "TypeError",
      "redirected to /elsewhere with redirect: \"error\""
    ]))
  );
  server.await.unwrap();
}

#[tokio::test]
async fn fetch_rejects_with_a_type_error_when_the_request_fails() {
  let code = r#"export default async () => {
    const errors = [];
    for (const [url, init] of [["not a url", {}], ["http://127.0.0.1:1", {}], ["http://127.0.0.1:1", { body: 1 }]]) {
      await fetch(url, init).catch((error) => errors.push(error.constructor.name));
    }
    return errors;
  }"#;
  let output = execute(
    code,
    "test",
    &Recorder::default(),
    &json!(null),
    None,
    HEAP_LIMIT,
  )
  .await;
  assert_eq!(
    output.ok(),
    Some(json!(["TypeError", "TypeError", "TypeError"]))
  );
}

#[tokio::test]
async fn set_timeout_defers_calls_in_delay_order_with_their_args() {
  let code = r#"export default async () => {
    const order = [];
    await new Promise((resolve) => {
      setTimeout(() => order.push("late"), 20);
      setTimeout((value) => order.push(value), 5, "early");
      setTimeout(resolve, 40);
      order.push("sync");
    });
    return order;
  }"#;
  let output = execute(
    code,
    "test",
    &Recorder::default(),
    &json!(null),
    Some(Duration::from_secs(5)),
    HEAP_LIMIT,
  )
  .await;
  assert_eq!(output.ok(), Some(json!(["sync", "early", "late"])));
}

#[tokio::test]
async fn clear_timeout_cancels_a_pending_call() {
  let code = r#"export default async () => {
    const order = [];
    await new Promise((resolve) => {
      const cancelled = setTimeout(() => order.push("cancelled"), 5);
      clearTimeout(cancelled);
      clearTimeout(undefined);
      setTimeout(() => order.push("kept"), 10);
      setTimeout(resolve, 20);
    });
    return order;
  }"#;
  let output = execute(
    code,
    "test",
    &Recorder::default(),
    &json!(null),
    Some(Duration::from_secs(5)),
    HEAP_LIMIT,
  )
  .await;
  assert_eq!(output.ok(), Some(json!(["kept"])));
}

#[tokio::test]
async fn set_interval_repeats_until_cleared() {
  let code = r#"export default async () => {
    const ticks = [];
    await new Promise((resolve, reject) => {
      let count = 0;
      const id = setInterval((value) => {
        ticks.push(value);
        count += 1;
        if (count === 3) clearInterval(id);
      }, 5, "tick");
      setTimeout(() => resolve(ticks.length), 30);
    });
    return ticks;
  }"#;
  let output = execute(
    code,
    "test",
    &Recorder::default(),
    &json!(null),
    Some(Duration::from_secs(5)),
    HEAP_LIMIT,
  )
  .await;
  assert_eq!(output.ok(), Some(json!(["tick", "tick", "tick"])));
}

#[tokio::test]
async fn abort_controller_aborts_once_and_notifies_listeners() {
  let code = r#"export default async () => {
    const controller = new AbortController();
    const signal = controller.signal;
    const heard = [];
    const listener = (event) => heard.push(["listener", event.type, event.target === signal]);
    signal.addEventListener("abort", listener);
    signal.addEventListener("abort", () => heard.push(["removed"]));
    signal.addEventListener("abort", (event) => heard.push(["baseline", event.type]));
    signal.removeEventListener("abort", listener);
    signal.onabort = (event) => heard.push(["onabort", event.currentTarget === signal]);
    const before = [signal.aborted, signal.reason, signal.throwIfAborted()];
    controller.abort("stop");
    controller.abort("again");
    signal.addEventListener("abort", () => heard.push(["late"]));
    let thrown;
    try {
      signal.throwIfAborted();
    } catch (error) {
      thrown = error;
    }
    return { heard, before, after: [signal.aborted, signal.reason, thrown] };
  }"#;
  let output = execute(
    code,
    "test",
    &Recorder::default(),
    &json!(null),
    None,
    HEAP_LIMIT,
  )
  .await;
  assert_eq!(
    output.ok(),
    Some(json!({
      "heard": [["removed"], ["baseline", "abort"], ["onabort", true]],
      "before": [false, null, null],
      "after": [true, "stop", "stop"],
    }))
  );
}

#[tokio::test]
async fn abort_signal_factories_produce_aborted_signals() {
  let code = r#"export default async () => {
    const unnamed = AbortSignal.abort();
    const named = AbortSignal.abort("why");
    const timed = AbortSignal.timeout(5);
    await new Promise((resolve) => setTimeout(resolve, 20));
    return [
      unnamed.aborted,
      unnamed.reason.name,
      named.reason,
      timed.aborted,
      timed.reason.name,
      AbortSignal.timeout(1000).aborted,
    ];
  }"#;
  let output = execute(
    code,
    "test",
    &Recorder::default(),
    &json!(null),
    Some(Duration::from_secs(5)),
    HEAP_LIMIT,
  )
  .await;
  assert_eq!(
    output.ok(),
    Some(json!([
      true,
      "AbortError",
      "why",
      true,
      "TimeoutError",
      false
    ]))
  );
}

#[tokio::test]
async fn event_target_dispatches_to_listeners_in_order() {
  let code = r#"export default () => {
    class Target extends EventTarget {}
    const target = new Target();
    const heard = [];
    const listener = function (event) {
      heard.push(["listener", this === target, event.target === target, event.currentTarget === target]);
    };
    target.addEventListener("go", listener);
    target.addEventListener("go", listener);
    target.addEventListener("go", () => heard.push(["once"]), { once: true });
    target.addEventListener("go", (event) => heard.push(["capture", event.eventPhase]), true);
    target.removeEventListener("go", listener);
    target.addEventListener("go", listener);
    target.oncgo = "ignored";
    target.ongo = (event) => heard.push(["on", event.type]);
    const event = new Event("go");
    const returned = target.dispatchEvent(event);
    target.dispatchEvent(event);
    return {
      heard,
      returned,
      phase: event.eventPhase,
      current: event.currentTarget,
      target: event.target === target,
    };
  }"#;
  let output = execute(
    code,
    "test",
    &Recorder::default(),
    &json!(null),
    None,
    HEAP_LIMIT,
  )
  .await;
  assert_eq!(
    output.ok(),
    Some(json!({
      "heard": [
        ["once"],
        ["capture", 2],
        ["listener", true, true, true],
        ["on", "go"],
        ["capture", 2],
        ["listener", true, true, true],
        ["on", "go"],
      ],
      "returned": true,
      "phase": 0,
      "current": null,
      "target": true,
    }))
  );
}

#[tokio::test]
async fn custom_event_carries_its_detail() {
  let code = r#"export default () => {
    const target = new EventTarget();
    const heard = [];
    target.addEventListener("go", (event) => heard.push([event.detail, event instanceof CustomEvent, event instanceof Event, event.type]));
    target.ongo = (event) => heard.push(event.detail);
    target.dispatchEvent(new CustomEvent("go", { detail: { n: 1 } }));
    target.dispatchEvent(new CustomEvent("go"));
    const bad = [];
    for (const run of [() => new CustomEvent(), () => new CustomEvent("x").detail, () => new Event("x").detail]) {
      try {
        bad.push(run());
      } catch (error) {
        bad.push(error.constructor.name);
      }
    }
    return { heard, bad };
  }"#;
  let output = execute(
    code,
    "test",
    &Recorder::default(),
    &json!(null),
    None,
    HEAP_LIMIT,
  )
  .await;
  assert_eq!(
    output.ok(),
    Some(json!({
      "heard": [[{ "n": 1 }, true, true, "go"], { "n": 1 }, [null, true, true, "go"], null],
      "bad": ["TypeError", null, null],
    }))
  );
}

#[tokio::test]
async fn event_target_honours_cancel_and_stop_and_reports_failures() {
  let code = r#"export default () => {
    const recorder = new EventTarget();
    const heard = [];
    recorder.addEventListener("a", () => heard.push("first"));
    recorder.addEventListener("a", () => { throw new Error("boom"); });
    recorder.addEventListener("a", (event) => { heard.push("third"); event.preventDefault(); });
    const cancelable = new Event("a", { cancelable: true });
    const returned = recorder.dispatchEvent(cancelable);

    recorder.addEventListener("b", (event) => { heard.push("b"); event.stopImmediatePropagation(); });
    recorder.addEventListener("b", () => heard.push("skipped"));
    recorder.dispatchEvent(new Event("b"));

    const errors = [];
    for (const run of [
      () => recorder.dispatchEvent({}),
      () => new Event(),
      () => new Event("a", { cancelable: true }).composedPath(),
    ]) {
      try {
        run();
        errors.push(null);
      } catch (error) {
        errors.push(error.constructor.name);
      }
    }

    let nested;
    const event = new Event("a");
    recorder.addEventListener("a", () => {
      try {
        recorder.dispatchEvent(event);
        nested = null;
      } catch (error) {
        nested = error.constructor.name;
      }
    }, { once: true });
    recorder.dispatchEvent(event);

    return { heard, returned, prevented: cancelable.defaultPrevented, errors, nested };
  }"#;
  let recorder = Recorder::default();
  let output = execute(code, "test", &recorder, &json!(null), None, HEAP_LIMIT).await;
  assert_eq!(
    output.ok(),
    Some(json!({
      "heard": ["first", "third", "b", "first", "third"],
      "returned": false,
      "prevented": true,
      "errors": ["TypeError", "TypeError", null],
      "nested": "TypeError",
    }))
  );
  assert_eq!(recorder.stderr.lock().len(), 2);
}

#[tokio::test]
async fn shell_runs_the_program_with_one_argument_per_value() {
  let code = r#"export default async () =>
    (await $`printf ${"%s|"} ${"a b"} x${1}y ${["c", 2]}`).stdout"#;
  let output = execute(
    code,
    "test",
    &Recorder::default(),
    &json!(null),
    None,
    HEAP_LIMIT,
  )
  .await;
  assert_eq!(output.ok(), Some(json!("a b|x1y|c|2|")));
}

#[tokio::test]
async fn shell_passes_input_env_and_cwd_and_reads_the_output() {
  let code = r#"export default async () => {
    const greeting = $({ env: { GREETING: "hi" } });
    return [
      (await greeting({ input: "piped" })`cat`).stdout,
      (await greeting`printenv GREETING`).stdout,
      (await $`pwd`).stdout.trim().endsWith("/src"),
      (await $({ cwd: "platform" })`pwd`).stdout.trim().endsWith("/src/platform"),
      (await $`printf ${"a\nb\n"}`).lines(),
      (await $`printf ${'{"n":1}'}`).json(),
    ];
  }"#;
  let output = execute(
    code,
    "test",
    &Recorder::default(),
    &json!(null),
    None,
    HEAP_LIMIT,
  )
  .await;
  assert_eq!(
    output.ok(),
    Some(json!(["piped", "hi\n", true, true, ["a", "b"], { "n": 1 }]))
  );
}

#[tokio::test]
async fn shell_rejects_a_failed_command_unless_nothrow() {
  let code = r#"export default async () => {
    const error = await $`sh -c ${"echo oops >&2; exit 3"}`.catch((error) => error);
    const output = await $({ nothrow: true })`false`;
    return [error instanceof ShellError, error.message, error.output.exitCode, output.exitCode];
  }"#;
  let output = execute(
    code,
    "test",
    &Recorder::default(),
    &json!(null),
    None,
    HEAP_LIMIT,
  )
  .await;
  assert_eq!(
    output.ok(),
    Some(json!([true, "sh exited with code 3: oops", 3, 1]))
  );
}

#[tokio::test]
async fn shell_rejects_with_a_type_error_when_the_program_cannot_start() {
  let code = r"export default async () => {
    const errors = [];
    for (const run of [() => $`spark-no-such-program`, () => $``]) {
      await run().catch((error) => errors.push(error.constructor.name));
    }
    return errors;
  }";
  let output = execute(
    code,
    "test",
    &Recorder::default(),
    &json!(null),
    None,
    HEAP_LIMIT,
  )
  .await;
  assert_eq!(output.ok(), Some(json!(["TypeError", "TypeError"])));
}

#[tokio::test]
async fn throws_past_the_heap_limit() {
  let code = r#"export default () => "x".repeat(8 * 1024 * 1024).length"#;
  let output = execute(
    code,
    "test",
    &Recorder::default(),
    &json!(null),
    None,
    4 * 1024 * 1024,
  )
  .await;
  assert!(
    matches!(output, Err(QuickJsError::Exception { .. })),
    "{output:?}"
  );
}

/// A fresh directory holding `files`, given by path from it, and the bindings importing from
/// its `workflow` subdirectory, rooted at its `root` subdirectory.
async fn importing(files: &[(&str, &str)]) -> Recorder {
  let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
  for (path, contents) in files {
    let path = dir.join(path);
    tokio::fs::create_dir_all(path.parent().unwrap())
      .await
      .unwrap();
    tokio::fs::write(path, contents).await.unwrap();
  }
  tokio::fs::create_dir_all(dir.join("root/workflow"))
    .await
    .unwrap();
  Recorder {
    imports: Some((dir.join("root/workflow"), dir.join("root"))),
    ..Recorder::default()
  }
}

async fn run_importing(
  code: &str,
  bindings: &Recorder,
) -> Result<serde_json::Value, QuickJsError> {
  execute(code, "node-1.ts", bindings, &json!(null), None, HEAP_LIMIT).await
}

#[tokio::test]
async fn imports_typescript_and_javascript_files_by_relative_path() {
  let bindings = importing(&[
    (
      "root/workflow/math.ts",
      "import { base } from '../shared/base.js';\nexport const add = (a: number): number => a + base;",
    ),
    ("root/shared/base.js", "export const base = 40;"),
  ])
  .await;
  let code = "import { add } from './math.ts';\nexport default () => add(2);";

  let output = run_importing(code, &bindings).await.unwrap();

  assert_eq!(output, json!(42));
}

#[tokio::test]
async fn imports_a_module_shared_by_two_importers_once() {
  let bindings = importing(&[
    (
      "root/workflow/a.ts",
      "import { count } from './counter.ts';\nexport const a = count();",
    ),
    (
      "root/workflow/b.ts",
      "import { count } from './counter.ts';\nexport const b = count();",
    ),
    (
      "root/workflow/counter.ts",
      "let n = 0;\nexport const count = () => ++n;",
    ),
  ])
  .await;
  let code =
    "import { a } from './a.ts';\nimport { b } from './b.ts';\nexport default () => [a, b];";

  let output = run_importing(code, &bindings).await.unwrap();

  assert_eq!(output, json!([1, 2]));
}

#[tokio::test]
async fn rejects_imports_outside_the_root() {
  let bindings = importing(&[("outside.ts", "export const x = 1;")]).await;
  let code = "import { x } from '../../outside.ts';\nexport default () => x;";

  let error = run_importing(code, &bindings).await.unwrap_err();

  assert!(
    matches!(&error, QuickJsError::Import { source, .. } if source.kind() == io::ErrorKind::PermissionDenied),
    "{error:?}"
  );
}

#[cfg(unix)]
#[tokio::test]
async fn rejects_symlinks_leading_outside_the_root() {
  let bindings = importing(&[("outside.ts", "export const x = 1;")]).await;
  let (dir, root) = bindings.imports.clone().unwrap();
  tokio::fs::symlink(
    root.parent().unwrap().join("outside.ts"),
    dir.join("link.ts"),
  )
  .await
  .unwrap();
  let code = "import { x } from './link.ts';\nexport default () => x;";

  let error = run_importing(code, &bindings).await.unwrap_err();

  assert!(
    matches!(&error, QuickJsError::Import { source, .. } if source.kind() == io::ErrorKind::PermissionDenied),
    "{error:?}"
  );
}

#[tokio::test]
async fn rejects_imports_without_an_extension_or_relative_path() {
  let bindings = importing(&[("root/workflow/lib.ts", "export const x = 1;")]).await;

  for specifier in ["./lib", "lib.ts", "/lib.ts"] {
    let code = format!("import {{ x }} from '{specifier}';\nexport default () => x;");

    let error = run_importing(&code, &bindings).await.unwrap_err();

    assert!(
      matches!(&error, QuickJsError::Import { source, .. } if source.kind() == io::ErrorKind::InvalidInput),
      "{specifier}: {error:?}"
    );
  }
}

#[tokio::test]
async fn rejects_imports_without_an_import_root() {
  let code = "import { x } from './lib.ts';\nexport default () => x;";

  let error = run_importing(code, &Recorder::default()).await.unwrap_err();

  assert!(
    matches!(&error, QuickJsError::Import { source, .. } if source.kind() == io::ErrorKind::Unsupported),
    "{error:?}"
  );
}

#[tokio::test]
async fn rejects_dynamic_imports() {
  let bindings = importing(&[("root/workflow/lib.ts", "export const x = 1;")]).await;
  let code = "export default async () => (await import('./lib.ts')).x;";

  let error = run_importing(code, &bindings).await.unwrap_err();

  assert!(matches!(error, QuickJsError::Exception { .. }), "{error:?}");
}
