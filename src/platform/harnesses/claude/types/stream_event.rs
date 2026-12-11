/// A raw streaming event from the model API. Events spark does not translate are `Other`.
#[derive(serde::Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum StreamEvent {
  MessageStart,
  MessageStop,
  #[serde(other)]
  Other,
}
