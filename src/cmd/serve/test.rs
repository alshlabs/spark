use std::path::Path;

use sha2::Digest;
use sha2::Sha256;

use super::app_icon::AppIcon;
use super::app_icon::manifest;
use super::config::Config;
use super::handlers::conversation_key;
use super::handlers::valid_history_key;

const SCSS: &str = include_str!("web/iframe.scss");
const EMBED: &str = include_str!("web/services/embed.service.ts");
const DOC: &str = include_str!("web/docs/iframe-integration.md");

fn css_variables(block: &str) -> Vec<String> {
  let mut names = Vec::new();
  for (start, _) in block.match_indices("--") {
    let rest = &block[start + 2..];
    let len = rest
      .find(|c: char| !(c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'))
      .unwrap_or(rest.len());
    if len > 0 && rest[len..].starts_with(':') {
      names.push(rest[..len].to_owned());
    }
  }
  names
}

// Hosts may set exactly the variables of the first `:root` block in
// iframe.scss (TOKENS in embed.service.ts), and the integration guide
// documents each.
#[test]
fn theme_tokens_match_css() {
  let root = SCSS.split_once("\n:root {").unwrap().1;
  let root = root.split_once("\n}").unwrap().0;
  let mut css = css_variables(root);

  let tokens = EMBED.split_once("export const TOKENS = [").unwrap().1;
  let tokens = tokens.split_once("];").unwrap().0;
  let mut tokens: Vec<String> = tokens
    .split(',')
    .map(|t| t.trim().trim_matches('"').to_owned())
    .filter(|t| !t.is_empty())
    .collect();

  css.sort();
  tokens.sort();
  assert_eq!(css, tokens);
  for token in &tokens {
    assert!(DOC.contains(&format!("`{token}`")), "docs miss `{token}`");
  }
}

#[test]
fn enabled_by_default() {
  for (yaml, expected) in [
    (
      "mcp_servers: {}",
      ["web_search", "wiki_read_only"].as_slice(),
    ),
    ("default_enabled_mcps: []", &[]),
    ("default_enabled_mcps:\n  - browser", &["browser"]),
  ] {
    let servers = Config::from_yaml(yaml).unwrap().mcp_servers;
    let mut enabled = vec!["browser", "web_search", "wiki_read_only"];
    enabled.retain(|name| servers.enabled_by_default(name));
    assert_eq!(enabled, expected, "{yaml}");
  }
}

#[test]
fn invalid_config_does_not_leak() {
  for yaml in ["mcp_servers: {}", "mcp_servers:\n  # wiki:\n"] {
    assert_eq!(
      Config::from_yaml(yaml).unwrap().mcp_servers.names().count(),
      0
    );
  }
  for yaml in [
    "mcp_servers:\n  wiki: Bearer secret",
    "mcp_servers:\n  wiki:\n    type: http\n    url: http://x\n    headers: Bearer secret",
    "mcp_servers:\n  wiki:\n    type: stdio\n    url: http://x",
    "mcp_servers:\n  wiki:\n    type: http\n    url: secret",
    "mcp_servers:\n  wiki:\n    type: http\n    url: http://x\n    session: secret",
    "mcp_servers:\n  wi-ki:\n    type: http\n    url: http://x",
    "mcp_servers:\n  wiki:\n    type: http\n    url: http://x\n    headers:\n      A: \"secret\\n\"",
  ] {
    let err = Config::from_yaml(yaml).err().expect(yaml);
    assert!(!format!("{err:?}").contains("secret"), "{err:?}");
  }
}

#[test]
fn frame_ancestors() {
  for (yaml, expected) in [
    ("mcp_servers: {}", "frame-ancestors 'self'"),
    ("iframe:", "frame-ancestors 'self'"),
    (
      "iframe:\n  allowed_origins:\n    - https://Wiki.Example.com\n    - http://localhost:3000\n    - https://example.org:8443",
      "frame-ancestors 'self' https://wiki.example.com http://localhost:3000 https://example.org:8443",
    ),
  ] {
    let config = Config::from_yaml(yaml).unwrap();
    assert_eq!(config.frame_ancestors, expected, "{yaml}");
  }
  assert_eq!(Config::default().frame_ancestors, "frame-ancestors 'self'");

  for yaml in [
    "iframe: {}",
    "iframe:\n  allowed_origins:",
    "iframe:\n  allowed_origins: []",
    "iframe:\n  allowed_origins: https://secret.example.com",
    "iframe:\n  secret: []",
  ] {
    let err = Config::from_yaml(yaml).err().expect(yaml);
    assert!(!format!("{err:?}").contains("secret"), "{err:?}");
  }
  for entry in [
    "",
    "secret.example.com",
    "ftp://secret.example.com",
    "//secret.example.com",
    "https://",
    "https://:443",
    "https://secret.example.com/",
    "https://secret.example.com/path",
    "https://secret.example.com?q",
    "https://secret.example.com#f",
    "https://user@secret.example.com",
    "https://*.secret.example.com",
    "*",
    "'self'",
    "https://secret.example.com ",
    " https://secret.example.com",
    "https://secret example.com",
    "https://secret.example.com\n",
    "https://secret.example.com;",
    "https://secret.example.com,https://example.org",
    "https://secret..example.com",
    "https://secret.example.com.",
    "https://secret_.example.com",
    "https://s\u{e9}cret.example.com",
    "https://[::1]",
    "https://secret.example.com:",
    "https://secret.example.com:0",
    "https://secret.example.com:65536",
    "https://secret.example.com:+443",
    "https://secret.example.com:http",
    "https://secret.example.com:1:2",
  ] {
    let entries = serde_json::json!(["https://example.org", entry]);
    let yaml = format!("iframe:\n  allowed_origins: {entries}");
    let err = Config::from_yaml(&yaml).err().expect(&yaml).to_string();
    assert!(err.contains("entry 2"), "{entry:?}: {err}");
    assert!(!err.contains("secret"), "{err}");
  }
}

#[test]
fn history_keys() {
  let longest = "k".repeat(260);
  for key in [
    "a",
    "https://wiki.example.com/Handbook?x=1#y",
    "~!",
    &longest,
  ] {
    assert!(valid_history_key(key), "{key}");
  }
  let too_long = "k".repeat(261);
  for key in [
    "",
    " ",
    "a b",
    "a\tb",
    "a\n",
    "\u{7f}",
    "caf\u{e9}",
    &too_long,
  ] {
    assert!(!valid_history_key(key), "{key:?}");
  }
}

#[test]
fn conversation_keys() {
  assert_ne!(
    conversation_key("a@example.com/b", "c", "1"),
    conversation_key("a@example.com", "b/c", "1")
  );
}

#[test]
fn naming_model() {
  for (yaml, expected) in [
    ("naming_model: deepseek-flash", Some("deepseek-flash")),
    ("naming_model:", None),
    ("naming_model: \"\"", None),
    ("mcp_servers: {}", None),
  ] {
    let config = Config::from_yaml(yaml).unwrap();
    assert_eq!(config.naming_model.as_deref(), expected, "{yaml}");
  }
}

#[test]
fn title() {
  for (yaml, expected) in [
    ("app:\n  title: Acme Chat", "Acme Chat"),
    ("app:", "Spark"),
    ("app:\n  title:", "Spark"),
    ("app:\n  title: \" \"", "Spark"),
    ("mcp_servers: {}", "Spark"),
  ] {
    assert_eq!(Config::from_yaml(yaml).unwrap().title, expected, "{yaml}");
  }
  assert_eq!(Config::default().title, "Spark");
}

#[test]
fn iframe_name() {
  let iframe = "iframe:\n  allowed_origins: [https://example.org]";
  for (yaml, expected) in [
    ("mcp_servers: {}".to_owned(), "Spark"),
    ("app:\n  title: Acme".to_owned(), "Acme"),
    (format!("app:\n  title: Acme\n{iframe}"), "Acme"),
    (
      format!("app:\n  title: Acme\n{iframe}\n  name: \" \""),
      "Acme",
    ),
    (
      format!("app:\n  title: Acme\n{iframe}\n  name: Helper"),
      "Helper",
    ),
  ] {
    let config = Config::from_yaml(&yaml).unwrap();
    assert_eq!(config.iframe_name, expected, "{yaml}");
  }
  assert_eq!(Config::default().iframe_name, "Spark");
}

#[test]
fn app_icons() {
  let png =
    std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/cmd/serve/web/icon-512.png"));
  let png = png.unwrap();
  let svg = include_bytes!("web/icon.svg").to_vec();
  for (bytes, content_type, sizes) in [
    (png.clone(), "image/png", "512x512"),
    (svg, "image/svg+xml", "any"),
  ] {
    let icon = AppIcon::new(bytes).unwrap();
    assert_eq!(icon.content_type, content_type);
    let manifest = manifest("Acme", Some(&icon)).unwrap();
    let manifest: serde_json::Value = serde_json::from_slice(&manifest).unwrap();
    assert_eq!(manifest["name"], "Acme");
    assert_eq!(manifest["short_name"], "Acme");
    assert_eq!(
      manifest["icons"],
      serde_json::json!([{ "src": "/favicon.ico", "sizes": sizes, "type": content_type }])
    );
  }
  let mut wide = png.clone();
  wide[19] = 1;
  for bytes in [wide, png[..20].to_vec(), b"GIF89a".to_vec(), Vec::new()] {
    assert!(AppIcon::new(bytes).is_err());
  }

  let default: serde_json::Value =
    serde_json::from_slice(&manifest("Spark", None).unwrap()).unwrap();
  let file: serde_json::Value = serde_json::from_str(include_str!("web/manifest.json")).unwrap();
  assert_eq!(default, file);
}

#[test]
fn example_config() {
  // Its variables must be set, so use ones that cargo always sets.
  let yaml = include_str!("../../../config.example.yml")
    .replace("${env.WIKI_API_KEY}", "${env.CARGO_PKG_NAME}")
    .replace("${env.GITEA_TOKEN}", "${env.CARGO_PKG_NAME}");
  Config::from_yaml(&yaml).unwrap();
}

// Browsers never ask again for a vendored file they have (`web_files` in
// main.rs), so its name must change with its content.
#[test]
fn vendored_names_have_content_hash() {
  let web = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/cmd/serve/web");
  for library in std::fs::read_dir(web.join("vendor")).unwrap() {
    let library = library.unwrap().path();
    for file in std::fs::read_dir(&library).unwrap() {
      let path = file.unwrap().path();
      let Some(stem) = path.extension().and(path.file_stem()) else {
        continue; // licences
      };
      let hash = stem.to_str().unwrap().rsplit_once('-').unwrap().1;
      let digest = Sha256::digest(std::fs::read(&path).unwrap());
      let prefix = u32::from_be_bytes(digest[..4].try_into().unwrap());
      let expected = format!("{prefix:08x}");
      assert_eq!(hash, expected, "{}", path.display());
    }
  }

  // An unknown path gets index.html, so a wrong name isn't an obvious error.
  for source in ["index.html", "iframe.html", "style.scss"] {
    let text = std::fs::read_to_string(web.join(source)).unwrap();
    for (start, _) in text.match_indices("vendor/") {
      let file = text[start..].split('"').next().unwrap();
      assert!(web.join(file).is_file(), "{source}: {file}");
    }
  }
}
