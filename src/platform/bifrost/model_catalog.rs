use std::collections::HashMap;

/// An invalid model list in the server config.
#[derive(Debug, thiserror::Error)]
pub enum ModelCatalogError {
  #[error("model_config: {0:?} is listed twice")]
  DuplicateModel(String),
  #[error("model_reporting_mappings: the alias {0:?} is listed twice")]
  DuplicateAlias(String),
  #[error("model_reporting_mappings: {0:?} is listed twice")]
  DuplicateMapping(String),
  #[error("model_reporting_mappings: {0:?} must be <provider>/<model>")]
  NoProvider(String),
}

/// A model to offer, as written in the server config.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelConfig {
  alias: String,
  model_id: String,
  sort: Option<i64>,
  access: Vec<String>,
  #[serde(default)]
  reasoning_levels: Vec<String>,
  #[serde(default)]
  capabilities: Vec<Capability>,
  #[serde(default)]
  settings: ModelSettings,
}

/// What a model can do besides reading and writing text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Capability {
  /// Reads images in the user's messages.
  Image,
}

/// The provider models whose usage is shown as `alias`, as written in the
/// server config.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelReportingMapping {
  alias: String,
  models: Vec<String>,
}

/// Sampling settings to send with every request to a model.
#[derive(Clone, Debug, Default, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct ModelSettings {
  #[serde(skip_serializing_if = "Option::is_none")]
  pub temperature: Option<f64>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub top_p: Option<f64>,
}

#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Model {
  pub name: String,
  /// The name to show.
  pub label: String,
  /// In the order to offer them; empty if the model has none.
  pub reasoning_levels: Vec<String>,
  pub capabilities: Vec<Capability>,
  pub settings: ModelSettings,
}

/// The models to offer, and the names to report usage under.
#[derive(Debug, Default)]
pub struct ModelCatalog {
  /// With the levels that may use each, in menu order.
  models: Vec<(Vec<String>, Model)>,
  pub(super) reported_names: Vec<String>,
  /// Positions in `reported_names` by `<provider>/<model>`.
  reported: HashMap<String, usize>,
}

impl ModelCatalog {
  pub fn new(
    mut configs: Vec<ModelConfig>,
    mappings: Vec<ModelReportingMapping>,
  ) -> Result<Self, ModelCatalogError> {
    let mut catalog = Self::default();
    configs.sort_by_cached_key(|c| (c.sort.is_none(), c.sort, c.alias.to_lowercase()));
    for config in configs {
      if catalog
        .models
        .iter()
        .any(|(_, model)| model.name == config.model_id)
      {
        return Err(ModelCatalogError::DuplicateModel(config.model_id));
      }
      let model = Model {
        name: config.model_id,
        label: config.alias,
        reasoning_levels: config.reasoning_levels,
        capabilities: config.capabilities,
        settings: config.settings,
      };
      catalog.models.push((config.access, model));
    }

    for (position, mapping) in mappings.into_iter().enumerate() {
      if catalog.reported_names.contains(&mapping.alias) {
        return Err(ModelCatalogError::DuplicateAlias(mapping.alias));
      }
      catalog.reported_names.push(mapping.alias);
      for model in mapping.models {
        if !model.contains('/') {
          return Err(ModelCatalogError::NoProvider(model));
        }
        if catalog.reported.contains_key(&model) {
          return Err(ModelCatalogError::DuplicateMapping(model));
        }
        catalog.reported.insert(model, position);
      }
    }
    Ok(catalog)
  }

  pub(super) fn models_for_level(
    &self,
    level: &str,
  ) -> Vec<Model> {
    self
      .models
      .iter()
      .filter(|(access, _)| access.iter().any(|allowed| allowed == level))
      .map(|(_, model)| model.clone())
      .collect()
  }

  pub(super) fn has_capability(
    &self,
    model: &str,
    capability: Capability,
  ) -> bool {
    self
      .models
      .iter()
      .any(|(_, listed)| listed.name == model && listed.capabilities.contains(&capability))
  }

  pub(super) fn models_with(
    &self,
    capability: Capability,
  ) -> Vec<&str> {
    self
      .models
      .iter()
      .filter(|(_, model)| model.capabilities.contains(&capability))
      .map(|(_, model)| model.name.as_str())
      .collect()
  }

  /// The position in `reported_names` of the name for this provider's model.
  pub(super) fn reported_as(
    &self,
    provider: &str,
    model: &str,
  ) -> Option<usize> {
    self.reported.get(&format!("{provider}/{model}")).copied()
  }
}
