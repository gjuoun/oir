//! Config-based model resolution (OIR-65): model id -> models entry ->
//! provider entry -> ModelSpec. No id-prefix guessing.

use crate::kernel::catalog::{CatalogError, ModelSpec};

use super::types::Config;

impl Config {
    /// Configured model ids, sorted (BTreeMap order).
    pub fn known_model_ids(&self) -> Vec<String> {
        self.models.keys().cloned().collect()
    }

    /// Resolves a configured model id to its spec. Unknown model errors
    /// list the configured model ids; unknown provider names both.
    pub fn resolve_model(&self, id: &str) -> Result<ModelSpec, CatalogError> {
        let id = id.trim();
        let model = self
            .models
            .get(id)
            .ok_or_else(|| CatalogError::UnknownModel {
                id: id.to_owned(),
                known: self.known_model_ids(),
            })?;
        let provider =
            self.providers
                .get(&model.provider)
                .ok_or_else(|| CatalogError::UnknownProvider {
                    model: id.to_owned(),
                    provider: model.provider.clone(),
                })?;
        Ok(ModelSpec {
            id: id.to_owned(),
            wire: provider.api,
            base_url: provider.base_url.clone(),
            credential: provider.credential.clone(),
            caps: model.caps.clone(),
        })
    }
}
