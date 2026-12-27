use std::collections::BTreeMap;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;

use super::McpConnection;
use super::McpError;
use super::McpServer;
use super::McpServerConfig;
use super::McpServers;
use super::McpServersError;
use super::McpSession;
use super::UserValues;

/// A fake MCP server that accepts `Bearer good`, replies as an event stream
/// and lists its tools on two pages. Its sessions are `s1`, `s2`, …; the calls
/// recorded are `<session> <method>`.
async fn fake_server() -> (String, Arc<Mutex<Vec<String>>>) {
  let calls = Arc::new(Mutex::new(Vec::new()));
  let shared = Arc::clone(&calls);
  let server = uhttp::Server::builder()
    .handler(move |mut req: uhttp::Request, res: uhttp::Response| {
      let shared = Arc::clone(&shared);
      async move {
        if req.headers.get("authorization").unwrap() != "Bearer good" {
          return res.status(401).body("no");
        }
        assert_eq!(req.headers.get("x-extra").unwrap(), "1");
        let session = req
          .headers
          .get("mcp-session-id")
          .map(|id| id.to_str().unwrap().to_owned());
        if session.is_some() {
          assert_eq!(req.headers.get("mcp-protocol-version").unwrap(), "v");
        }
        if req.method == "DELETE" {
          shared
            .lock()
            .unwrap()
            .push(format!("{} DELETE", session.unwrap()));
          return res.status(202).empty();
        }
        let body = uhttp::body::bytes(&mut req.body).await?;
        let message: serde_json::Value = serde_json::from_slice(&body)?;
        let method = message["method"].as_str().unwrap().to_owned();
        let session = {
          let mut calls = shared.lock().unwrap();
          let session = if method == "initialize" {
            let opened = calls.iter().filter(|c| c.ends_with("initialize")).count();
            format!("s{}", opened + 1)
          } else {
            session.unwrap()
          };
          calls.push(format!("{session} {method}"));
          session
        };
        let params = &message["params"];
        let result = match method.as_str() {
          "initialize" => serde_json::json!({ "protocolVersion": "v" }),
          "tools/list" if params["cursor"].is_null() => serde_json::json!({
            "tools": [{ "name": "one", "inputSchema": { "type": "object" } }], "nextCursor": "2",
          }),
          "tools/list" => serde_json::json!({
            "tools": [{ "name": "two", "inputSchema": { "type": "object" } }],
          }),
          "tools/call" => serde_json::json!({
            "content": [{ "type": "text", "text": params["arguments"].to_string() }],
            "isError": params["name"] == "fails",
          }),
          _ => return res.status(202).empty(),
        };
        let reply = serde_json::json!({ "jsonrpc": "2.0", "id": message["id"], "result": result });
        res
          .header("content-type", "text/event-stream")
          .header("mcp-session-id", session)
          .body(format!(
            "event: message\r\ndata: {{\"jsonrpc\":\"2.0\",\"method\":\"notifications/message\"}}\r\n\r\ndata: {reply}\n\n"
          ))
      }
    })
    .bind(("127.0.0.1", 0))
    .await
    .unwrap();
  let url = format!("http://{}/mcp", server.local_addr());
  server.spawn();
  (url, calls)
}

const EMAIL: &str = "jane@example.com";

fn parse(yaml: &str) -> Result<McpServers, McpServersError> {
  McpServers::new(serde_saphyr::from_str(yaml).unwrap(), None)
}

fn server(
  servers: &McpServers,
  name: &str,
  gateway_key: &str,
  variables: &[(&str, &str)],
) -> Result<McpServer, McpError> {
  let variables: HashMap<String, String> = variables
    .iter()
    .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
    .collect();
  servers.server(
    name,
    UserValues {
      gateway_key,
      email: EMAIL,
      variables: &variables,
    },
  )
}

fn servers(url: &str) -> McpServers {
  parse(&format!(
    "  wiki:\n    type: http\n    url: {url}\n    headers:\n      Authorization: Bearer ${{user.gateway_user_api_key}}\n      X-Extra: \"1\"\n"
  ))
  .unwrap()
}

#[tokio::test]
async fn lists_and_calls_tools() {
  let (url, calls) = fake_server().await;
  let servers = servers(&url);
  let http = reqwest::Client::new();
  let bad = server(&servers, "wiki", "bad", &[]).unwrap();
  assert!(matches!(
    McpConnection::open(&http, &bad).await,
    Err(McpError::Unauthorized)
  ));

  let good = server(&servers, "wiki", "good", &[]).unwrap();
  let connection = McpConnection::open(&http, &good).await.unwrap();
  let tools = connection.list_tools().await.unwrap();
  let names: Vec<_> = tools.iter().map(|t| t.name.as_str()).collect();
  assert_eq!(names, ["one", "two"]);
  assert_eq!(
    connection.call_tool("one", r#"{"a":1}"#).await,
    r#"{"a":1}"#
  );
  assert_eq!(connection.call_tool("fails", "").await, "error: {}");
  assert!(
    connection
      .call_tool("one", "{")
      .await
      .starts_with("error: the arguments")
  );
  assert_eq!(
    *calls.lock().unwrap(),
    [
      "s1 initialize",
      "s1 notifications/initialized",
      "s1 tools/list",
      "s1 tools/list",
      "s1 tools/call",
      "s1 tools/call"
    ]
  );
}

/// Waits until `count` sessions have ended: that happens in the background.
async fn wait_for_ended(
  calls: &Mutex<Vec<String>>,
  count: usize,
) {
  tokio::time::timeout(Duration::from_secs(5), async {
    while calls
      .lock()
      .unwrap()
      .iter()
      .filter(|c| c.ends_with("DELETE"))
      .count()
      < count
    {
      tokio::time::sleep(Duration::from_millis(5)).await;
    }
  })
  .await
  .unwrap();
}

#[tokio::test]
async fn session_scopes() {
  for (scope, expected) in [
    ("", ["s1 tools/call", "s1 tools/call"]),
    ("    session: turn\n", ["s1 tools/call", "s1 tools/call"]),
    ("    session: call\n", ["s2 tools/call", "s3 tools/call"]),
  ] {
    let (url, calls) = fake_server().await;
    let servers = parse(&format!(
      "  wiki:\n    type: http\n    url: {url}\n{scope}    headers:\n      Authorization: Bearer good\n      X-Extra: \"1\"\n"
    ))
    .unwrap();
    let server = server(&servers, "wiki", "", &[]).unwrap();

    let (session, tools) = McpSession::open(&reqwest::Client::new(), server)
      .await
      .unwrap();
    assert_eq!(tools.len(), 2);
    assert_eq!(session.call_tool("one", "{}").await, "{}");
    assert_eq!(session.call_tool("fails", "").await, "error: {}");
    drop(session);

    let opened = if expected[0] == expected[1] { 1 } else { 3 };
    wait_for_ended(&calls, opened).await;
    let calls = calls.lock().unwrap();
    let tool_calls: Vec<_> = calls.iter().filter(|c| c.ends_with("tools/call")).collect();
    assert_eq!(tool_calls, expected);
    for n in 1..=opened {
      let ended = format!("s{n} DELETE");
      assert_eq!(calls.iter().filter(|c| **c == ended).count(), 1);
    }
  }
}

/// A fake Gitea server that tells whose token it got, or refuses the token.
async fn fake_gitea() -> String {
  let server = uhttp::Server::builder()
    .handler(
      move |mut req: uhttp::Request, res: uhttp::Response| async move {
        let token = req.headers.get("authorization").cloned();
        let body = uhttp::body::bytes(&mut req.body).await?;
        let message: serde_json::Value = serde_json::from_slice(&body)?;
        let result = match message["method"].as_str().unwrap() {
          "initialize" => serde_json::json!({ "protocolVersion": "v" }),
          "tools/list" => serde_json::json!({
            "tools": [{ "name": "get_me", "inputSchema": { "type": "object" } }],
          }),
          "tools/call" if token.as_ref().is_some_and(|t| t == "Bearer mine") => serde_json::json!({
            "content": [{ "type": "text", "text": r#"{"login":"jane"}"# }],
          }),
          "tools/call" => serde_json::json!({
            "content": [{ "type": "text", "text": "token lacks a scope" }], "isError": true,
          }),
          _ => return res.status(202).empty(),
        };
        res.json(serde_json::json!({ "jsonrpc": "2.0", "id": message["id"], "result": result }))
      },
    )
    .bind(("127.0.0.1", 0))
    .await
    .unwrap();
  let url = format!("http://{}", server.local_addr());
  server.spawn();
  url
}

#[test]
fn tools_from_config() {
  assert!(McpServers::default().tools().is_empty());
  let servers = parse(
    "  web_search:
    type: http
    url: http://x
  gitea:
    type: http
    url: http://x
    needs: [{key: TOKEN, description: '[Create one](https://x/tokens)'}, {key: ORG}]
    headers:
      Authorization: Bearer ${needs.TOKEN}
      X-Org: ${needs.ORG}
",
  )
  .unwrap();
  let tools = servers.tools();
  let tools: Vec<_> = tools
    .iter()
    .map(|tool| (tool.name.as_str(), tool.server, tool.needs.len()))
    .collect();
  assert_eq!(
    tools,
    [("Gitea", "gitea", 2), ("Web Search", "web_search", 0)]
  );
  let needs = &servers.tools()[0].needs;
  assert_eq!(needs[0].description, None);
  assert_eq!(needs[1].description, Some("[Create one](https://x/tokens)"));
  assert!(matches!(
    server(&servers, "wiki", "", &[]),
    Err(McpError::NotConfigured)
  ));

  let missing = server(&servers, "gitea", "", &[("TOKEN", "t")]);
  assert!(matches!(missing, Err(McpError::Missing(name)) if name == "ORG"));
  let gitea = server(&servers, "gitea", "", &[("TOKEN", "t"), ("ORG", "o")]).unwrap();
  assert_eq!(gitea.headers["authorization"], "Bearer t");
  assert_eq!(gitea.headers["x-org"], "o");
}

#[test]
fn needs_match_headers() {
  let with_needs = |needs: &str| {
    parse(&format!(
      "  wiki:\n    type: http\n    url: http://x\n    needs: {needs}\n    headers:\n      X-Test: ${{needs.A}}\n"
    ))
  };
  assert!(with_needs("[{key: A}]").is_ok());
  assert!(matches!(
    with_needs("[]").err(),
    Some(McpServersError::Variable { .. })
  ));
  assert!(matches!(
    with_needs("[{key: A}, {key: B}]").err(),
    Some(McpServersError::UnusedNeed { variable, .. }) if variable == "B"
  ));
  assert!(matches!(
    with_needs("[{key: A}, {key: 'B C'}]").err(),
    Some(McpServersError::NeedName { .. })
  ));
  assert!(matches!(
    with_needs("[{key: A}, {key: A}]").err(),
    Some(McpServersError::DuplicateNeed { variable, .. }) if variable == "A"
  ));
}

#[test]
fn needs_values() {
  let servers = parse(
    "  gitea:\n    type: http\n    url: http://x\n    needs:\n      - key: TOKEN\n        default: '${env.CARGO_PKG_NAME}'\n    headers:\n      Authorization: Bearer ${needs.TOKEN}\n",
  )
  .unwrap();
  let package = env!("CARGO_PKG_NAME");
  let shared = server(&servers, "gitea", "", &[]).unwrap();
  assert_eq!(
    shared.headers["authorization"],
    format!("Bearer {package}").as_str()
  );
  let own = server(&servers, "gitea", "", &[("TOKEN", "mine")]).unwrap();
  assert_eq!(own.headers["authorization"], "Bearer mine");
  assert!(servers.tools()[0].needs[0].has_default);

  let required = parse(
    "  github:\n    type: http\n    url: http://x\n    needs: [{key: TOKEN}]\n    headers:\n      Authorization: Bearer ${needs.TOKEN}\n",
  )
  .unwrap();
  assert!(matches!(
    server(&required, "github", "", &[]),
    Err(McpError::Missing(name)) if name == "TOKEN"
  ));
  assert!(!required.tools()[0].needs[0].has_default);
}

#[test]
fn needs_invalid_defaults() {
  let with_default = |default: &str| {
    parse(&format!(
      "  gitea:\n    type: http\n    url: http://x\n    needs:\n      - key: TOKEN\n        default: {default}\n    headers:\n      Authorization: Bearer ${{needs.TOKEN}}\n"
    ))
  };
  for default in [
    "''",
    "\"secret\\nvalue\"",
    "'${needs.TOKEN}'",
    "'${user.gateway_user_api_key}'",
    "'a${secret'",
    "'${env.}'",
    "'${user.email}'",
    "'${base64(''a'')}'",
    "'${format(''{0}'', ''a'')}'",
  ] {
    let err = with_default(default).err().expect(default);
    assert!(
      matches!(err, McpServersError::NeedDefault { .. }),
      "{default}: {err}"
    );
    assert!(err.to_string().contains("\"TOKEN\""), "{err}");
    if default.contains("secret") {
      assert!(!err.to_string().contains("secret"), "{err}");
    }
  }
  let err = with_default("'secret ${env.SPARK_TEST_UNSET}'")
    .err()
    .unwrap();
  assert!(matches!(err, McpServersError::Environment { .. }), "{err}");
  assert!(
    err.to_string().contains("the default of \"TOKEN\""),
    "{err}"
  );
  assert!(err.to_string().contains("\"SPARK_TEST_UNSET\""), "{err}");
  assert!(!err.to_string().contains("secret"), "{err}");
}

#[test]
fn configured_names() {
  let servers = parse(
    "  a_wiki:
    type: http
    name: ' Team Wiki '
    url: http://x
  blank_name:
    type: http
    name: ' '
    url: http://x
",
  )
  .unwrap();
  let tools = servers.tools();
  let tools: Vec<_> = tools
    .iter()
    .map(|tool| (tool.name.as_str(), tool.server))
    .collect();
  assert_eq!(
    tools,
    [("Blank Name", "blank_name"), ("Team Wiki", "a_wiki")]
  );
}

#[test]
fn allowed_users() {
  let with_users = |users: &str| {
    parse(&format!(
      "  wiki:\n    type: http\n    url: http://x\n{users}"
    ))
    .unwrap()
  };
  for (users, jane, joe) in [
    ("", true, true),
    ("    allowed_users: [' Jane@Example.com ']\n", true, false),
    ("    allowed_users: []\n", false, false),
  ] {
    let servers = with_users(users);
    assert_eq!(servers.allows("wiki", "jane@example.com"), jane, "{users}");
    assert_eq!(servers.allows("wiki", "joe@example.com"), joe, "{users}");
    assert!(!servers.allows("other", "jane@example.com"));
  }

  let empty: Result<BTreeMap<String, McpServerConfig>, _> =
    serde_saphyr::from_str("wiki:\n  type: http\n  url: http://x\n  allowed_users:\n");
  let open = empty.is_ok_and(|configs| {
    McpServers::new(configs, None)
      .unwrap()
      .allows("wiki", "jane@example.com")
  });
  assert!(!open);
}

fn with_header(value: &str) -> Result<McpServers, McpServersError> {
  parse(&format!(
    "  wiki:\n    type: http\n    url: http://x\n    headers:\n      X-Test: '{}'\n",
    value.replace('\'', "''")
  ))
}

#[test]
fn header_variables() {
  let package = env!("CARGO_PKG_NAME");
  for (value, expected) in [
    ("plain $5 {a}", "plain $5 {a}".to_owned()),
    (
      "Bearer ${user.gateway_user_api_key}",
      "Bearer sk-1".to_owned(),
    ),
    ("Bearer ${env.CARGO_PKG_NAME}", format!("Bearer {package}")),
    (
      "${env.CARGO_PKG_NAME}:${user.gateway_user_api_key}/${user.gateway_user_api_key}",
      format!("{package}:sk-1/sk-1"),
    ),
    ("${user.email}", EMAIL.to_owned()),
    (
      "${base64(user.email)}",
      "amFuZUBleGFtcGxlLmNvbQ==".to_owned(),
    ),
    ("Basic ${base64('ab')}", "Basic YWI=".to_owned()),
    ("${'a}, (b)''c'}", "a}, (b)'c".to_owned()),
    ("${base64('a}, (b)''c')}", "YX0sIChiKSdj".to_owned()),
    ("${format('{{{0}}}', 'x')}", "{x}".to_owned()),
    ("${format('{0}-{0}', 'a', 'b')}", "a-a".to_owned()),
    (
      "${ base64 ( format ( '{1}{0}', 'a', 'b' ) ) }",
      "YmE=".to_owned(),
    ),
  ] {
    let servers = with_header(value).unwrap();
    let server = server(&servers, "wiki", "sk-1", &[]).unwrap();
    assert_eq!(server.headers["x-test"], expected.as_str(), "{value}");
    assert!(server.headers["x-test"].is_sensitive());
  }
  let servers = with_header("${user.gateway_user_api_key}").unwrap();
  let other = server(&servers, "wiki", "sk-2", &[]).unwrap();
  assert_eq!(other.headers["x-test"], "sk-2");
  assert!(matches!(
    server(&servers, "wiki", "a\nb", &[]),
    Err(McpError::Token(_))
  ));

  for value in [
    "secret ${req.email}",
    "secret ${secret}",
    "secret ${env.}",
    "secret ${env.A B}",
    "secret ${env.PATH",
    "secret ${user.name}",
    "secret ${ }",
    "secret ${user.email",
    "secret ${base64('a'}",
    "secret ${base64('a', 'b')}",
    "secret ${base64()}",
    "secret ${BASE64('a')}",
    "secret ${upper('a')}",
    "secret ${'a' 'b'}",
    "secret ${'a' + 'b'}",
    "secret ${'abc}",
    "secret ${base64(user.email}",
    "secret ${format(user.email)}",
    "secret ${format('{1}', 'a')}",
    "secret ${format('{x}', 'a')}",
    "secret ${format('{', 'a')}",
    "secret ${format('}', 'a')}",
    "secret ${format('{0}')}",
    "secret ${format('{0}', 'a'}",
    "secret ${format('{+0}', 'a')}",
  ] {
    let err = with_header(value).err().expect(value);
    assert!(matches!(err, McpServersError::Variable { .. }), "{value}");
    assert!(!err.to_string().contains("secret"), "{err}");
  }
  let err = with_header("secret ${env.SPARK_TEST_UNSET}").err().unwrap();
  assert!(err.to_string().contains("\"SPARK_TEST_UNSET\""), "{err}");
  assert!(!err.to_string().contains("secret"), "{err}");
  let err = with_header("secret ${base64(env.SPARK_TEST_UNSET)}")
    .err()
    .unwrap();
  assert!(matches!(err, McpServersError::Environment { .. }), "{err}");
}

#[test]
fn needs_in_calls() {
  let jira = "  jira:\n    type: http\n    url: http://x\n    needs: [{key: JIRA_TOKEN}]\n    headers:\n      Authorization: Basic ${base64(format('{0}:{1}', user.email, needs.JIRA_TOKEN))}\n";
  let servers = parse(jira).unwrap();
  let own = server(&servers, "jira", "", &[("JIRA_TOKEN", "t")]).unwrap();
  assert_eq!(
    own.headers["authorization"],
    "Basic amFuZUBleGFtcGxlLmNvbTp0"
  );
  assert!(matches!(
    server(&servers, "jira", "", &[]),
    Err(McpError::Missing(name)) if name == "JIRA_TOKEN"
  ));

  let used = |needs: &str| {
    parse(&format!(
      "  wiki:\n    type: http\n    url: http://x\n    needs: {needs}\n    headers:\n      X-Test: ${{base64(needs.A)}}\n"
    ))
  };
  assert!(used("[{key: A}]").is_ok());
  assert!(matches!(
    used("[{key: A}, {key: B}]").err(),
    Some(McpServersError::UnusedNeed { variable, .. }) if variable == "B"
  ));
}

#[tokio::test]
async fn accounts() {
  let url = fake_gitea().await;
  let servers = parse(&format!(
    "  gitea:\n    type: http\n    url: {url}\n    needs: [{{key: TOKEN}}]\n    headers:\n      Authorization: Bearer ${{needs.TOKEN}}\n"
  ))
  .unwrap();
  let http = reqwest::Client::new();
  let mine = server(&servers, "gitea", "", &[("TOKEN", "mine")]).unwrap();
  let mine = McpConnection::open(&http, &mine).await.unwrap();
  assert_eq!(mine.account().await.unwrap(), "jane");
  let bad = server(&servers, "gitea", "", &[("TOKEN", "bad")]).unwrap();
  let bad = McpConnection::open(&http, &bad).await.unwrap();
  assert!(matches!(bad.account().await, Err(McpError::Refused(_))));
}
