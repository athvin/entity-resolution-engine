//! Provider selection for browser AI. Tenant credentials always stay on the first-party API.

use crate::ai_review::{BEDROCK_MODEL_ENV, Deployment, PROVIDER_ENV};

const DEFAULT_ANTHROPIC_MODEL: &str = "claude-opus-5";
const NO_DEPLOYMENT_KEY: &str =
    "AI is not configured for this deployment (ANTHROPIC_API_KEY is unset)";

#[derive(Clone)]
pub(crate) struct ProviderConfig {
    deployment: Result<Option<Deployment>, String>,
    anthropic_model: String,
}

impl Default for ProviderConfig {
    fn default() -> Self {
        Self {
            deployment: Ok(None),
            anthropic_model: DEFAULT_ANTHROPIC_MODEL.into(),
        }
    }
}

impl ProviderConfig {
    pub(crate) fn from_lookup(get: &dyn Fn(&str) -> Option<String>) -> Self {
        let provider = get("ERWEB_AI_PROVIDER");
        let bedrock = provider
            .as_deref()
            .is_some_and(|p| p.trim().eq_ignore_ascii_case("bedrock"));
        let assistant_model = get("ERWEB_ASSISTANT_MODEL");
        let deployment = Deployment::from_lookup(&|key| match key {
            PROVIDER_ENV => provider.clone(),
            BEDROCK_MODEL_ENV => assistant_model.clone(),
            "ER_ANTHROPIC_API_KEY" => get("ANTHROPIC_API_KEY").or_else(|| get(key)),
            "ER_ANTHROPIC_BASE_URL" => get("ANTHROPIC_BASE_URL"),
            _ => get(key),
        });
        let anthropic_model = if bedrock {
            // The configured assistant model on Bedrock names an inference profile.
            DEFAULT_ANTHROPIC_MODEL.to_owned()
        } else {
            assistant_model.unwrap_or_else(|| DEFAULT_ANTHROPIC_MODEL.to_owned())
        };
        Self {
            deployment,
            anthropic_model,
        }
    }

    pub(crate) fn deployment_available(&self) -> bool {
        matches!(&self.deployment, Ok(Some(_)))
    }

    pub(crate) fn select(
        &self,
        enabled: bool,
        chosen_model: Option<&str>,
        has_own_key: bool,
        own_key: Option<String>,
    ) -> Result<(Deployment, String), String> {
        if !enabled {
            return Err("AI is switched off for this tenant".into());
        }
        let anthropic_model = chosen_model.unwrap_or(&self.anthropic_model);
        if has_own_key {
            let api_key = own_key.ok_or("this tenant's stored AI key could not be read")?;
            return Ok((
                Deployment::Anthropic {
                    api_key,
                    base_url: er_ai::anthropic::DEFAULT_BASE_URL.into(),
                },
                anthropic_model.to_owned(),
            ));
        }
        let deployment = self
            .deployment
            .as_ref()
            .map_err(|_| "the deployment's browser AI provider is misconfigured")?
            .as_ref()
            .ok_or(NO_DEPLOYMENT_KEY)?;
        Ok((
            deployment.clone(),
            deployment.model_for(Some(anthropic_model)),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tenant_keys_use_anthropic_even_on_a_bedrock_deployment() {
        let config = ProviderConfig::from_lookup(&|name| match name {
            "ERWEB_AI_PROVIDER" => Some("bedrock".into()),
            "ERWEB_ASSISTANT_MODEL" => Some("fixture-bedrock-profile".into()),
            "AWS_REGION" => Some("us-east-1".into()),
            "ANTHROPIC_BASE_URL" => Some("http://127.0.0.1:9999".into()),
            _ => None,
        });
        let (deployment, name) = config
            .select(true, Some("tenant-model"), false, None)
            .unwrap();
        assert!(matches!(deployment, Deployment::Bedrock(_)));
        assert_eq!(name, "fixture-bedrock-profile");

        for (choice, expected) in [
            (Some("tenant-model"), "tenant-model"),
            (None, DEFAULT_ANTHROPIC_MODEL),
        ] {
            let (deployment, model) = config
                .select(true, choice, true, Some("tenant-key".into()))
                .unwrap();
            let Deployment::Anthropic { api_key, base_url } = deployment else {
                panic!("expected the tenant's first-party API")
            };
            assert_eq!(api_key, "tenant-key");
            assert_eq!(base_url, er_ai::anthropic::DEFAULT_BASE_URL);
            assert_eq!(model, expected);
        }
        assert!(
            config
                .select(true, None, true, None)
                .unwrap_err()
                .contains("could not be read")
        );
        assert!(
            config
                .select(false, None, false, None)
                .unwrap_err()
                .contains("switched off")
        );
    }
}
