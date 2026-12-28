//! Config-based model resolution (OIR-65): model id -> models entry ->
//! provider entry -> ModelSpec. No id-prefix guessing.

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::kernel::catalog::{CatalogError, ModelSpec};

use super::types::Config;

impl Config {
    /// Clears the surfaces a `type: oir` peer session must not see: peer
    /// templates (no recursive peers) and the `<layerfs>` section (LayerFS
    /// belongs to the main session only), even when the config enables
    /// `experimental_layerfs`.
    pub fn clear_peer_surface(&mut self) {
        self.peer_templates = Arc::new(Vec::new());
        self.peer_errors = Arc::new(Vec::new());
        self.experimental_layerfs = false;
    }

    /// Configured model ids, sorted (BTreeMap order).
    pub fn known_model_ids(&self) -> Vec<String> {
        self.models.keys().cloned().collect()
    }

    /// Resolves the `media_read` per-kind map into model specs (OIR-108).
    /// An unknown model id is an error naming the config key.
    pub fn resolve_media_read(&self) -> Result<BTreeMap<String, ModelSpec>, String> {
        let mut out = BTreeMap::new();
        for (kind, id) in &self.media_read {
            let spec = self.resolve_model(id).map_err(|err| {
                format!("media_read.{kind}: {err} (config key media_read.{kind})")
            })?;
            out.insert(kind.clone(), spec);
        }
        Ok(out)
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
