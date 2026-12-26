use anyhow::Context;

const PNG_START: &[u8] = b"\x89PNG\r\n\x1a\n";

/// The app's icon from the config file, for the browser tab and the installed app.
pub struct AppIcon {
  pub content_type: &'static str,
  /// As in a web app manifest: `512x512`, or `any` if it scales.
  pub sizes: String,
  pub bytes: Vec<u8>,
}

impl AppIcon {
  /// Accepts an SVG or a square PNG.
  pub fn new(bytes: Vec<u8>) -> anyhow::Result<Self> {
    if let Some(chunk) = bytes.strip_prefix(PNG_START) {
      let (width, height) = png_size(chunk).context("not a valid PNG")?;
      anyhow::ensure!(
        width == height,
        "must be square, but is {width}x{height} pixels"
      );
      return Ok(Self {
        content_type: "image/png",
        sizes: format!("{width}x{height}"),
        bytes,
      });
    }
    anyhow::ensure!(
      std::str::from_utf8(&bytes).is_ok_and(|text| text.contains("<svg")),
      "must be an SVG or a PNG"
    );
    Ok(Self {
      content_type: "image/svg+xml",
      sizes: "any".to_owned(),
      bytes,
    })
  }
}

/// The size in the header chunk, which starts with its length and type.
fn png_size(chunk: &[u8]) -> Option<(u32, u32)> {
  let (width, rest) = chunk.get(8..)?.split_first_chunk()?;
  let (height, _) = rest.split_first_chunk()?;
  Some((u32::from_be_bytes(*width), u32::from_be_bytes(*height)))
}

/// `web/manifest.json` with the app's name and icon.
pub fn manifest(
  title: &str,
  icon: Option<&AppIcon>,
) -> anyhow::Result<Vec<u8>> {
  let mut manifest: serde_json::Map<String, serde_json::Value> =
    serde_json::from_str(include_str!("web/manifest.json"))?;
  manifest.insert("name".to_owned(), title.into());
  manifest.insert("short_name".to_owned(), title.into());
  if let Some(icon) = icon {
    manifest.insert(
      "icons".to_owned(),
      serde_json::json!([{ "src": "/favicon.ico", "sizes": icon.sizes, "type": icon.content_type }]),
    );
  }
  Ok(serde_json::to_vec(&manifest)?)
}
