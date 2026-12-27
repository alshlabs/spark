use super::McpServers;

/// An MCP server as people see it.
pub struct Tool<'a> {
  pub name: String,
  pub server: &'a str,
  /// The variables its headers use that each user can set for themselves.
  pub needs: Vec<Need<'a>>,
}

/// A variable that a tool needs.
pub struct Need<'a> {
  pub name: &'a str,
  /// Whether the server has a shared value to use until the user sets their own.
  pub has_default: bool,
  /// Markdown that tells people how to get a value.
  pub description: Option<&'a str>,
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
        needs: configured
          .needs
          .iter()
          .map(|(name, need)| Need {
            name,
            has_default: need.default.is_some(),
            description: need.description.as_deref(),
          })
          .collect(),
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
