use std::collections::BTreeSet;

use super::McpServers;

/// An MCP server as people see it.
pub struct Tool<'a> {
  pub name: String,
  pub server: &'a str,
  /// The variables each user has to set before they can use it.
  pub needs: &'a BTreeSet<String>,
  /// Whether only the server's `allowed_users` may use it.
  pub restricted: bool,
}

impl McpServers {
  /// The tools of every server, by name, whoever may use them.
  pub fn tools(&self) -> Vec<Tool<'_>> {
    let mut tools: Vec<_> = self
      .servers
      .iter()
      .map(|(server, configured)| Tool {
        name: configured
          .display_name
          .clone()
          .unwrap_or_else(|| display_name(server)),
        server,
        needs: &configured.needs,
        restricted: configured.allowed_users.is_some(),
      })
      .collect();
    tools.sort_by(|a, b| a.name.cmp(&b.name));
    tools
  }
}

/// `web_search` as "Web Search".
fn display_name(server: &str) -> String {
  let mut name = String::new();
  for word in server.split('_') {
    let mut chars = word.chars();
    if let Some(first) = chars.next() {
      if !name.is_empty() {
        name.push(' ');
      }
      name.extend(first.to_uppercase());
      name.push_str(chars.as_str());
    }
  }
  name
}
