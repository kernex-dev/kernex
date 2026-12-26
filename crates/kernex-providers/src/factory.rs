use crate::error::ProviderError;
use kernex_core::error::KernexError;
use kernex_core::run::ModelTier;
use kernex_core::traits::Provider;
use std::path::PathBuf;

/// Default `max_tokens` ceiling applied when the caller does not set one.
///
/// 16 384 matches current guidance for non-streaming requests and stays well
/// under every current model's output ceiling (Sonnet/Haiku 64K, Opus 128K),
/// so it is safe as a blanket default. The previous 8 192 truncated longer
/// answers. Callers streaming very large outputs should raise it explicitly.
pub const DEFAULT_MAX_TOKENS: u32 = 16_384;

/// Configuration for dynamically creating a provider.
///
/// `Debug` is implemented manually so `api_key` is redacted: embedders log
/// configs, and a derived impl would print the key in plaintext.
#[derive(Clone)]
pub struct ProviderConfig {
    pub base_url: Option<String>,
    pub api_key: Option<String>,
    /// Explicit model name. Takes precedence over `tier`.
    pub model: Option<String>,
    pub max_tokens: Option<u32>,
    pub workspace_path: Option<PathBuf>,
    pub sandbox_profile: Option<kernex_sandbox::SandboxProfile>,
    /// The runtime data directory, already expanded (for example the value
    /// of `Runtime::data_dir`). Tool calls cannot write it. When `None` the
    /// sandbox protects the default location (`$KERNEX_DATA_DIR`, or
    /// `~/.kernex`).
    pub data_dir: Option<PathBuf>,
    /// The configuration file, when it lives outside `{data_dir}/config.toml`.
    /// Tool calls can neither read nor write it.
    pub config_path: Option<PathBuf>,
    /// The memory database, when it lives outside `{data_dir}/memory.db`.
    /// Tool calls can neither read nor write it.
    pub db_path: Option<PathBuf>,
    /// Which hosts the `web_fetch` tool may reach. The default is disabled:
    /// the tool is not offered to the model.
    pub web_fetch: crate::WebFetchPolicy,
    /// For the `claude-code` and `opencode` providers: run the agent CLI
    /// with its permission checks off when a request names no tools. The
    /// default is `false`, under which such a request may use only the
    /// CLI's read-only tools, the declared MCP servers' tools and the
    /// fetches `web_fetch` allows. A request with a tool list never runs
    /// with the bypass. The OS sandbox applies either way.
    pub cli_permission_bypass: bool,
    /// Performance/cost tier used to select a model when `model` is `None`.
    pub tier: Option<ModelTier>,
    /// HTTP request timeout in seconds (default: 120). Applies to all HTTP-based providers.
    pub timeout_secs: u64,
    /// For the `openai` provider: the API to send requests to. `None`
    /// follows the base URL: Responses for `api.openai.com` and its
    /// regional hosts, Chat Completions for any other. Set it for a proxy
    /// that implements Responses, or to keep OpenAI on Chat Completions.
    pub openai_api: Option<crate::openai::OpenAiApi>,
}

impl Default for ProviderConfig {
    fn default() -> Self {
        Self {
            base_url: None,
            api_key: None,
            model: None,
            max_tokens: None,
            workspace_path: None,
            sandbox_profile: None,
            data_dir: None,
            config_path: None,
            db_path: None,
            web_fetch: Default::default(),
            cli_permission_bypass: false,
            tier: None,
            timeout_secs: 120,
            openai_api: None,
        }
    }
}

impl std::fmt::Debug for ProviderConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProviderConfig")
            .field(
                "base_url",
                &self
                    .base_url
                    .as_deref()
                    .map(crate::http_retry::printable_url),
            )
            .field("api_key", &self.api_key.as_ref().map(|_| "[REDACTED]"))
            .field("model", &self.model)
            .field("max_tokens", &self.max_tokens)
            .field("workspace_path", &self.workspace_path)
            .field("sandbox_profile", &self.sandbox_profile)
            .field("data_dir", &self.data_dir)
            .field("config_path", &self.config_path)
            .field("db_path", &self.db_path)
            .field("web_fetch", &self.web_fetch)
            .field("cli_permission_bypass", &self.cli_permission_bypass)
            .field("tier", &self.tier)
            .field("timeout_secs", &self.timeout_secs)
            .field("openai_api", &self.openai_api)
            .finish()
    }
}

/// Reject any `base_url` that is not `https://...` for providers that send
/// an API key in the `Authorization` header. A typo or hostile config that
/// points an OpenAI-compatible provider at `http://attacker/v1` would leak
/// the key in cleartext on every request. This guard runs in
/// [`ProviderFactory::create`] for every keyed provider.
///
/// `None` is treated as "use the default https URL" and accepted.
fn require_https_for_keyed_provider(
    provider: &str,
    base_url: Option<&str>,
) -> Result<(), KernexError> {
    if let Some(url) = base_url {
        if !url.starts_with("https://") {
            return Err(ProviderError::Logic(format!("{provider}: base_url must use https:// when an API key is sent in the Authorization header (got '{}')", crate::http_retry::printable_url(url))).into());
        }
    }
    Ok(())
}

/// Resolve the model name: explicit `model` wins; else derive from `tier`; else `None`.
///
/// A `None` return means the caller's hardcoded default should apply.
fn resolve_model(provider: &str, model: Option<String>, tier: Option<ModelTier>) -> Option<String> {
    model.or_else(|| {
        tier.map(|t| model_from_tier(provider, t).to_string())
            .filter(|s| !s.is_empty())
    })
}

/// Map a provider name + tier to a concrete model identifier.
fn model_from_tier(provider: &str, tier: ModelTier) -> &'static str {
    match (provider, tier) {
        ("openai", ModelTier::Standard) => "gpt-6-luna",
        ("openai", ModelTier::Flagship) => "gpt-6.2-sol",
        ("anthropic", ModelTier::Standard) => "claude-sonnet-4-6",
        ("anthropic", ModelTier::Flagship) => "claude-opus-4-8",
        ("gemini", ModelTier::Standard) => "gemini-3.6-flash",
        ("gemini", ModelTier::Flagship) => "gemini-3.8-flash",
        ("ollama", ModelTier::Standard) => "llama3.2",
        ("ollama", ModelTier::Flagship) => "llama3.1:70b",
        ("openrouter", ModelTier::Standard) => "anthropic/claude-sonnet-4.6",
        ("openrouter", ModelTier::Flagship) => "anthropic/claude-opus-4.8",
        ("groq", ModelTier::Standard) => "openai/gpt-oss-120b",
        ("groq", ModelTier::Flagship) => "openai/gpt-oss-120b",
        ("mistral", ModelTier::Standard) => "mistral-small-latest",
        ("mistral", ModelTier::Flagship) => "mistral-large-latest",
        ("deepseek", ModelTier::Standard) => "deepseek-flash",
        ("deepseek", ModelTier::Flagship) => "deepseek-v4-pro",
        ("fireworks", ModelTier::Standard) => "accounts/fireworks/models/llama-v3p3-70b-instruct",
        ("fireworks", ModelTier::Flagship) => "accounts/fireworks/models/deepseek-r1",
        ("xai", ModelTier::Standard) => "grok-4.3",
        ("xai", ModelTier::Flagship) => "grok-4.7",
        // Bedrock: US cross-region inference profiles. kernex defaults to the
        // us-east-1 region, where these models are not available for in-region
        // on-demand, so the geo profile (`us.` prefix) is required. Non-US
        // regions must override with the matching prefix (eu./jp./au./global.).
        ("bedrock", ModelTier::Standard) => "us.anthropic.claude-sonnet-4-6",
        ("bedrock", ModelTier::Flagship) => "us.anthropic.claude-opus-4-7",
        // claude-code: model is passed as a hint to the CLI; tier does not apply.
        _ => "",
    }
}

/// Owned form of [`ProviderFactory::default_model`] for the factory arms.
/// Every caller names a provider that has a default, so the empty fallback
/// is unreachable in practice.
fn default_model_owned(provider: &str) -> String {
    ProviderFactory::default_model(provider)
        .unwrap_or_default()
        .to_string()
}

/// Factory to instantiate providers by string name.
pub struct ProviderFactory;

impl ProviderFactory {
    /// The model a provider uses when the caller sets neither `model` nor
    /// `tier` in [`ProviderConfig`].
    ///
    /// This is the single table the factory itself reads, so a caller that
    /// wants to show the effective model (a CLI banner, a log line) can ask
    /// for it instead of keeping a copy that drifts.
    ///
    /// Returns `None` for unknown names and for the CLI-backed providers
    /// (`claude-code`, `opencode`), which let the underlying CLI choose.
    /// `bedrock` is answered whether or not the `bedrock` feature is compiled.
    pub fn default_model(provider: &str) -> Option<&'static str> {
        match provider {
            "openai" => Some("gpt-6.2-sol"),
            "anthropic" => Some("claude-sonnet-4-6"),
            "gemini" => Some("gemini-3.6-flash"),
            "ollama" => Some("llama3.2"),
            "openrouter" => Some("anthropic/claude-sonnet-4.6"),
            "groq" => Some("openai/gpt-oss-120b"),
            "mistral" => Some("mistral-small-latest"),
            "deepseek" => Some("deepseek-flash"),
            "xai" => Some("grok-4.3"),
            "fireworks" => Some("accounts/fireworks/models/llama-v3p3-70b-instruct"),
            "bedrock" => Some("us.anthropic.claude-sonnet-4-6"),
            _ => None,
        }
    }

    /// Create a provider from a string name ("openai", "anthropic", "gemini", "ollama", "openrouter", "claude-code", "opencode").
    pub fn create(
        provider: &str,
        config: ProviderConfig,
    ) -> Result<Box<dyn Provider>, KernexError> {
        let sandbox_dirs = crate::SandboxDirs::from_config(&config);
        let web_fetch = config.web_fetch.clone();
        match provider.to_lowercase().as_str() {
            "openai" => {
                require_https_for_keyed_provider("openai", config.base_url.as_deref())?;
                let model = resolve_model("openai", config.model, config.tier)
                    .unwrap_or_else(|| default_model_owned("openai"));
                let p = crate::openai::OpenAiProvider::from_config(
                    config
                        .base_url
                        .unwrap_or_else(|| "https://api.openai.com/v1".to_string()),
                    config.api_key.unwrap_or_default(),
                    model,
                    config.workspace_path,
                )?
                .with_timeout(config.timeout_secs)
                .with_sandbox_profile(config.sandbox_profile.unwrap_or_default())
                .with_sandbox_dirs(sandbox_dirs)
                .with_web_fetch_policy(web_fetch);
                let p = match config.openai_api {
                    Some(api) => p.with_api(api),
                    None => p,
                };
                Ok(Box::new(p))
            }
            "anthropic" => {
                let model = resolve_model("anthropic", config.model, config.tier)
                    .unwrap_or_else(|| default_model_owned("anthropic"));
                let p = crate::anthropic::AnthropicProvider::from_config(
                    config.api_key.unwrap_or_default(),
                    model,
                    config.max_tokens.unwrap_or(DEFAULT_MAX_TOKENS),
                    config.workspace_path,
                )?
                .with_timeout(config.timeout_secs)
                .with_sandbox_profile(config.sandbox_profile.unwrap_or_default())
                .with_sandbox_dirs(sandbox_dirs)
                .with_web_fetch_policy(web_fetch);
                Ok(Box::new(p))
            }
            "gemini" => {
                let model = resolve_model("gemini", config.model, config.tier)
                    .unwrap_or_else(|| default_model_owned("gemini"));
                let p = crate::gemini::GeminiProvider::from_config(
                    config.api_key.unwrap_or_default(),
                    model,
                    config.workspace_path,
                )?
                .with_timeout(config.timeout_secs)
                .with_sandbox_profile(config.sandbox_profile.unwrap_or_default())
                .with_sandbox_dirs(sandbox_dirs)
                .with_web_fetch_policy(web_fetch);
                Ok(Box::new(p))
            }
            "ollama" => {
                let model = resolve_model("ollama", config.model, config.tier)
                    .unwrap_or_else(|| default_model_owned("ollama"));
                let p = crate::ollama::OllamaProvider::from_config(
                    config
                        .base_url
                        .unwrap_or_else(|| "http://localhost:11434".to_string()),
                    model,
                    config.workspace_path,
                )?
                .with_timeout(config.timeout_secs)
                .with_sandbox_profile(config.sandbox_profile.unwrap_or_default())
                .with_sandbox_dirs(sandbox_dirs)
                .with_web_fetch_policy(web_fetch);
                Ok(Box::new(p))
            }
            "openrouter" => {
                let model = resolve_model("openrouter", config.model, config.tier)
                    .unwrap_or_else(|| default_model_owned("openrouter"));
                let p = crate::openrouter::OpenRouterProvider::from_config(
                    config.api_key.unwrap_or_default(),
                    model,
                    config.workspace_path,
                )?
                .with_timeout(config.timeout_secs)
                .with_sandbox_profile(config.sandbox_profile.unwrap_or_default())
                .with_sandbox_dirs(sandbox_dirs)
                .with_web_fetch_policy(web_fetch);
                Ok(Box::new(p))
            }
            "claude-code" => {
                let p = crate::claude_code::ClaudeCodeProvider::from_config(
                    25,   // default turns
                    None, // no default tool list: each request decides
                    3600, // timeout
                    config.workspace_path,
                    5, // max resumes
                    config.model.unwrap_or_default(),
                    None, // oauth token
                )
                .with_sandbox_profile(config.sandbox_profile.unwrap_or_default())
                .with_sandbox_dirs(sandbox_dirs)
                .with_permission_bypass(config.cli_permission_bypass)
                .with_web_fetch_policy(web_fetch);
                Ok(Box::new(p))
            }
            "opencode" => {
                let p = crate::opencode::OpenCodeProvider::from_config(
                    3600, // timeout
                    config.workspace_path,
                    config.model.unwrap_or_default(),
                )
                .with_sandbox_profile(config.sandbox_profile.unwrap_or_default())
                .with_sandbox_dirs(sandbox_dirs)
                .with_permission_bypass(config.cli_permission_bypass)
                .with_web_fetch_policy(web_fetch);
                Ok(Box::new(p))
            }
            // OpenAI-compatible third-party providers.
            "groq" => {
                require_https_for_keyed_provider("groq", config.base_url.as_deref())?;
                let model = resolve_model("groq", config.model, config.tier)
                    .unwrap_or_else(|| default_model_owned("groq"));
                let p = crate::openai::OpenAiProvider::from_config(
                    config
                        .base_url
                        .unwrap_or_else(|| "https://api.groq.com/openai/v1".to_string()),
                    config.api_key.unwrap_or_default(),
                    model,
                    config.workspace_path,
                )?
                .with_timeout(config.timeout_secs)
                .with_name("groq")
                .with_api(crate::openai::OpenAiApi::ChatCompletions)
                .with_sandbox_profile(config.sandbox_profile.unwrap_or_default())
                .with_sandbox_dirs(sandbox_dirs)
                .with_web_fetch_policy(web_fetch);
                Ok(Box::new(p))
            }
            "mistral" => {
                require_https_for_keyed_provider("mistral", config.base_url.as_deref())?;
                let model = resolve_model("mistral", config.model, config.tier)
                    .unwrap_or_else(|| default_model_owned("mistral"));
                let p = crate::openai::OpenAiProvider::from_config(
                    config
                        .base_url
                        .unwrap_or_else(|| "https://api.mistral.ai/v1".to_string()),
                    config.api_key.unwrap_or_default(),
                    model,
                    config.workspace_path,
                )?
                .with_timeout(config.timeout_secs)
                .with_name("mistral")
                .with_api(crate::openai::OpenAiApi::ChatCompletions)
                .with_sandbox_profile(config.sandbox_profile.unwrap_or_default())
                .with_sandbox_dirs(sandbox_dirs)
                .with_web_fetch_policy(web_fetch);
                Ok(Box::new(p))
            }
            "deepseek" => {
                require_https_for_keyed_provider("deepseek", config.base_url.as_deref())?;
                let model = resolve_model("deepseek", config.model, config.tier)
                    .unwrap_or_else(|| default_model_owned("deepseek"));
                let p = crate::openai::OpenAiProvider::from_config(
                    config
                        .base_url
                        .unwrap_or_else(|| "https://api.deepseek.com/v1".to_string()),
                    config.api_key.unwrap_or_default(),
                    model,
                    config.workspace_path,
                )?
                .with_timeout(config.timeout_secs)
                .with_name("deepseek")
                .with_api(crate::openai::OpenAiApi::ChatCompletions)
                .with_sandbox_profile(config.sandbox_profile.unwrap_or_default())
                .with_sandbox_dirs(sandbox_dirs)
                .with_web_fetch_policy(web_fetch);
                Ok(Box::new(p))
            }
            "fireworks" => {
                require_https_for_keyed_provider("fireworks", config.base_url.as_deref())?;
                let model = resolve_model("fireworks", config.model, config.tier)
                    .unwrap_or_else(|| default_model_owned("fireworks"));
                let p = crate::openai::OpenAiProvider::from_config(
                    config
                        .base_url
                        .unwrap_or_else(|| "https://api.fireworks.ai/inference/v1".to_string()),
                    config.api_key.unwrap_or_default(),
                    model,
                    config.workspace_path,
                )?
                .with_timeout(config.timeout_secs)
                .with_name("fireworks")
                .with_api(crate::openai::OpenAiApi::ChatCompletions)
                .with_sandbox_profile(config.sandbox_profile.unwrap_or_default())
                .with_sandbox_dirs(sandbox_dirs)
                .with_web_fetch_policy(web_fetch);
                Ok(Box::new(p))
            }
            "xai" => {
                require_https_for_keyed_provider("xai", config.base_url.as_deref())?;
                let model = resolve_model("xai", config.model, config.tier)
                    .unwrap_or_else(|| default_model_owned("xai"));
                let p = crate::openai::OpenAiProvider::from_config(
                    config
                        .base_url
                        .unwrap_or_else(|| "https://api.x.ai/v1".to_string()),
                    config.api_key.unwrap_or_default(),
                    model,
                    config.workspace_path,
                )?
                .with_timeout(config.timeout_secs)
                .with_name("xai")
                .with_api(crate::openai::OpenAiApi::ChatCompletions)
                .with_sandbox_profile(config.sandbox_profile.unwrap_or_default())
                .with_sandbox_dirs(sandbox_dirs)
                .with_web_fetch_policy(web_fetch);
                Ok(Box::new(p))
            }
            #[cfg(feature = "bedrock")]
            "bedrock" => {
                let model = resolve_model("bedrock", config.model, config.tier)
                    .unwrap_or_else(|| default_model_owned("bedrock"));
                let region = config.base_url.unwrap_or_else(|| "us-east-1".to_string());
                let access_key_id = config.api_key.unwrap_or_default();
                let secret_access_key = std::env::var("AWS_SECRET_ACCESS_KEY").unwrap_or_default();
                let session_token = std::env::var("AWS_SESSION_TOKEN").ok();
                let p = crate::bedrock::BedrockProvider::from_config(
                    region,
                    access_key_id,
                    secret_access_key,
                    session_token,
                    model,
                    config.max_tokens.unwrap_or(DEFAULT_MAX_TOKENS),
                    config.workspace_path,
                )?
                .with_sandbox_profile(config.sandbox_profile.unwrap_or_default())
                .with_sandbox_dirs(sandbox_dirs);
                Ok(Box::new(p))
            }
            _ => Err(ProviderError::Logic(format!(
                "Unknown provider type: {provider}. Use one of: claude-code, opencode, \
                 anthropic, openai, ollama, gemini, openrouter, groq, mistral, deepseek, \
                 fireworks, xai"
            ))
            .into()),
        }
    }

    /// Returns a list of all supported provider names.
    ///
    /// Includes `"bedrock"` only when compiled with the `bedrock` feature.
    pub fn supported_providers() -> Vec<&'static str> {
        #[cfg(not(feature = "bedrock"))]
        return vec![
            "openai",
            "anthropic",
            "gemini",
            "ollama",
            "openrouter",
            "claude-code",
            "opencode",
            "groq",
            "mistral",
            "deepseek",
            "fireworks",
            "xai",
        ];
        #[cfg(feature = "bedrock")]
        vec![
            "openai",
            "anthropic",
            "gemini",
            "ollama",
            "openrouter",
            "claude-code",
            "opencode",
            "groq",
            "mistral",
            "deepseek",
            "fireworks",
            "xai",
            "bedrock",
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn https_check_accepts_https_and_none() {
        assert!(require_https_for_keyed_provider("openai", None).is_ok());
        assert!(
            require_https_for_keyed_provider("openai", Some("https://api.openai.com/v1")).is_ok()
        );
    }

    #[test]
    fn https_check_does_not_echo_credentials() {
        let msg = require_https_for_keyed_provider(
            "openai",
            Some("http://user:s3cret@proxy.example/v1?key=k"),
        )
        .unwrap_err()
        .to_string();
        assert!(!msg.contains("s3cret") && !msg.contains("key=k"), "{msg}");
        assert!(msg.contains("http://proxy.example/v1"), "{msg}");
    }

    #[test]
    fn debug_output_redacts_the_base_url() {
        let cfg = ProviderConfig {
            base_url: Some("https://user:s3cret@proxy.example/v1?key=k".into()),
            ..Default::default()
        };
        let text = format!("{cfg:?}");
        assert!(
            !text.contains("s3cret") && !text.contains("key=k"),
            "{text}"
        );
        assert!(text.contains("https://proxy.example/v1"), "{text}");
    }

    #[test]
    fn https_check_rejects_http_for_keyed_provider() {
        let err = require_https_for_keyed_provider("openai", Some("http://attacker.example/v1"))
            .unwrap_err();
        let msg = err.to_string();
        assert!(
            msg.contains("https://"),
            "expected https message, got: {msg}"
        );
        assert!(msg.contains("openai"));
    }

    #[test]
    fn factory_rejects_http_base_url_for_keyed_providers() {
        for provider in ["openai", "groq", "mistral", "deepseek", "fireworks", "xai"] {
            let cfg = ProviderConfig {
                base_url: Some("http://attacker.example/v1".to_string()),
                api_key: Some("sk-test".to_string()),
                ..Default::default()
            };
            let result = ProviderFactory::create(provider, cfg);
            assert!(result.is_err(), "{provider} should reject http:// base_url");
        }
    }

    #[test]
    fn factory_allows_http_base_url_for_ollama() {
        // Ollama is the only built-in provider that legitimately runs over
        // plain HTTP (default localhost). Verify the keyed-provider guard
        // does not affect it.
        let cfg = ProviderConfig {
            base_url: Some("http://localhost:11434".to_string()),
            ..Default::default()
        };
        assert!(ProviderFactory::create("ollama", cfg).is_ok());
    }

    #[test]
    fn provider_config_default() {
        let config = ProviderConfig::default();
        assert!(config.base_url.is_none());
        assert!(config.api_key.is_none());
        assert!(config.model.is_none());
        assert!(config.max_tokens.is_none());
        assert!(config.workspace_path.is_none());
        assert_eq!(config.timeout_secs, 120);
    }

    #[test]
    fn provider_config_debug_redacts_api_key() {
        let config = ProviderConfig {
            api_key: Some("sk-ant-secret-value".to_string()),
            ..Default::default()
        };
        let dbg = format!("{config:?}");
        assert!(!dbg.contains("sk-ant-secret-value"), "key leaked: {dbg}");
        assert!(dbg.contains("[REDACTED]"));
        // None must still read as None, not as a redaction marker.
        let empty = format!("{:?}", ProviderConfig::default());
        assert!(empty.contains("api_key: None"));
    }

    #[test]
    fn provider_config_with_values() {
        let config = ProviderConfig {
            base_url: Some("https://api.example.com".to_string()),
            api_key: Some("sk-test".to_string()),
            model: Some("gpt-4".to_string()),
            max_tokens: Some(4096),
            workspace_path: Some(PathBuf::from("/tmp")),
            sandbox_profile: None,
            data_dir: Some(PathBuf::from("/var/lib/agent")),
            config_path: None,
            db_path: None,
            web_fetch: Default::default(),
            cli_permission_bypass: false,
            tier: None,
            timeout_secs: 60,
            openai_api: Some(crate::openai::OpenAiApi::ChatCompletions),
        };
        assert_eq!(config.base_url, Some("https://api.example.com".to_string()));
        assert_eq!(config.model, Some("gpt-4".to_string()));
        assert_eq!(config.timeout_secs, 60);
    }

    #[test]
    fn factory_unknown_provider_error() {
        let result = ProviderFactory::create("unknown-provider", ProviderConfig::default());
        assert!(result.is_err());
        if let Err(e) = result {
            assert!(e.to_string().contains("Unknown provider type"));
        }
    }

    #[test]
    fn factory_supported_providers_list() {
        let providers = ProviderFactory::supported_providers();
        assert!(providers.contains(&"openai"));
        assert!(providers.contains(&"anthropic"));
        assert!(providers.contains(&"gemini"));
        assert!(providers.contains(&"ollama"));
        assert!(providers.contains(&"openrouter"));
        assert!(providers.contains(&"claude-code"));
        assert!(providers.contains(&"opencode"));
        assert!(providers.contains(&"groq"));
        assert!(providers.contains(&"mistral"));
        assert!(providers.contains(&"deepseek"));
        assert!(providers.contains(&"fireworks"));
        assert!(providers.contains(&"xai"));
        #[cfg(not(feature = "bedrock"))]
        assert_eq!(providers.len(), 12);
        #[cfg(feature = "bedrock")]
        assert_eq!(providers.len(), 13);
    }

    #[test]
    fn factory_case_insensitive() {
        // Unknown provider should fail regardless of case
        let result = ProviderFactory::create("UNKNOWN", ProviderConfig::default());
        assert!(result.is_err());
    }

    #[test]
    fn factory_creates_openai() {
        let config = ProviderConfig {
            api_key: Some("test-key".to_string()),
            workspace_path: Some(PathBuf::from("/tmp")),
            ..Default::default()
        };
        let result = ProviderFactory::create("openai", config);
        assert!(result.is_ok());
        let provider = result.unwrap();
        assert_eq!(provider.name(), "openai");
    }

    #[test]
    fn factory_creates_anthropic() {
        let config = ProviderConfig {
            api_key: Some("test-key".to_string()),
            workspace_path: Some(PathBuf::from("/tmp")),
            ..Default::default()
        };
        let result = ProviderFactory::create("anthropic", config);
        assert!(result.is_ok());
        let provider = result.unwrap();
        assert_eq!(provider.name(), "anthropic");
    }

    #[test]
    fn factory_creates_gemini() {
        let config = ProviderConfig {
            api_key: Some("test-key".to_string()),
            workspace_path: Some(PathBuf::from("/tmp")),
            ..Default::default()
        };
        let result = ProviderFactory::create("gemini", config);
        assert!(result.is_ok());
        let provider = result.unwrap();
        assert_eq!(provider.name(), "gemini");
    }

    #[test]
    fn factory_creates_ollama() {
        let config = ProviderConfig {
            workspace_path: Some(PathBuf::from("/tmp")),
            ..Default::default()
        };
        let result = ProviderFactory::create("ollama", config);
        assert!(result.is_ok());
        let provider = result.unwrap();
        assert_eq!(provider.name(), "ollama");
    }

    #[test]
    fn factory_creates_openrouter() {
        let config = ProviderConfig {
            api_key: Some("test-key".to_string()),
            workspace_path: Some(PathBuf::from("/tmp")),
            ..Default::default()
        };
        let result = ProviderFactory::create("openrouter", config);
        assert!(result.is_ok());
        let provider = result.unwrap();
        assert_eq!(provider.name(), "openrouter");
    }

    #[test]
    fn factory_creates_claude_code() {
        let config = ProviderConfig {
            workspace_path: Some(PathBuf::from("/tmp")),
            ..Default::default()
        };
        let result = ProviderFactory::create("claude-code", config);
        assert!(result.is_ok());
        let provider = result.unwrap();
        assert_eq!(provider.name(), "claude-code");
    }

    #[test]
    fn factory_creates_opencode() {
        let config = ProviderConfig {
            workspace_path: Some(PathBuf::from("/tmp")),
            model: Some("ollama/qwen3-coder:30b".into()),
            ..Default::default()
        };
        let provider = ProviderFactory::create("opencode", config).unwrap();
        assert_eq!(provider.name(), "opencode");
        assert!(!provider.requires_api_key());
    }

    #[test]
    fn model_from_tier_standard() {
        assert_eq!(
            model_from_tier("anthropic", ModelTier::Standard),
            "claude-sonnet-4-6"
        );
        assert_eq!(model_from_tier("openai", ModelTier::Standard), "gpt-6-luna");
        assert_eq!(
            model_from_tier("gemini", ModelTier::Standard),
            "gemini-3.6-flash"
        );
        assert_eq!(model_from_tier("ollama", ModelTier::Standard), "llama3.2");
        assert_eq!(
            model_from_tier("openrouter", ModelTier::Standard),
            "anthropic/claude-sonnet-4.6"
        );
    }

    #[test]
    fn model_from_tier_flagship() {
        assert_eq!(
            model_from_tier("anthropic", ModelTier::Flagship),
            "claude-opus-4-8"
        );
        assert_eq!(
            model_from_tier("openai", ModelTier::Flagship),
            "gpt-6.2-sol"
        );
        assert_eq!(
            model_from_tier("gemini", ModelTier::Flagship),
            "gemini-3.8-flash"
        );
        assert_eq!(
            model_from_tier("ollama", ModelTier::Flagship),
            "llama3.1:70b"
        );
        assert_eq!(
            model_from_tier("openrouter", ModelTier::Flagship),
            "anthropic/claude-opus-4.8"
        );
    }

    #[test]
    fn resolve_model_explicit_wins_over_tier() {
        let result = resolve_model(
            "anthropic",
            Some("my-custom-model".to_string()),
            Some(ModelTier::Flagship),
        );
        assert_eq!(result, Some("my-custom-model".to_string()));
    }

    #[test]
    fn resolve_model_tier_used_when_no_explicit_model() {
        let result = resolve_model("anthropic", None, Some(ModelTier::Standard));
        assert_eq!(result, Some("claude-sonnet-4-6".to_string()));
    }

    #[test]
    fn resolve_model_returns_none_when_both_absent() {
        let result = resolve_model("anthropic", None, None);
        assert!(result.is_none());
    }

    #[test]
    fn default_model_covers_every_api_provider() {
        for name in ProviderFactory::supported_providers() {
            let default = ProviderFactory::default_model(name);
            if name == "claude-code" || name == "opencode" {
                assert_eq!(default, None, "{name} lets its CLI choose the model");
            } else {
                assert!(
                    default.is_some_and(|m| !m.is_empty()),
                    "{name} has no default model"
                );
            }
        }
        assert_eq!(ProviderFactory::default_model("nope"), None);

        // The factory and an empty `[provider.<name>]` config agree.
        use kernex_core::config::{AnthropicConfig, GeminiConfig, OllamaConfig, OpenAiConfig};
        let empty = "{}";
        let core = [
            (
                "openai",
                serde_json::from_str::<OpenAiConfig>(empty).unwrap().model,
            ),
            (
                "anthropic",
                serde_json::from_str::<AnthropicConfig>(empty)
                    .unwrap()
                    .model,
            ),
            (
                "gemini",
                serde_json::from_str::<GeminiConfig>(empty).unwrap().model,
            ),
            (
                "ollama",
                serde_json::from_str::<OllamaConfig>(empty).unwrap().model,
            ),
        ];
        for (name, model) in core {
            assert_eq!(
                ProviderFactory::default_model(name),
                Some(model.as_str()),
                "{name}"
            );
        }
        assert_eq!(
            ProviderFactory::default_model("openai"),
            Some("gpt-6.2-sol")
        );
    }

    #[test]
    fn factory_creates_anthropic_with_tier() {
        let config = ProviderConfig {
            api_key: Some("sk-test".to_string()),
            workspace_path: Some(PathBuf::from("/tmp")),
            tier: Some(ModelTier::Standard),
            ..Default::default()
        };
        let result = ProviderFactory::create("anthropic", config);
        assert!(result.is_ok());
        assert_eq!(result.unwrap().name(), "anthropic");
    }

    #[test]
    fn factory_creates_groq() {
        let config = ProviderConfig {
            api_key: Some("gsk_test".to_string()),
            workspace_path: Some(PathBuf::from("/tmp")),
            ..Default::default()
        };
        let result = ProviderFactory::create("groq", config);
        assert!(result.is_ok());
        assert_eq!(result.unwrap().name(), "groq");
    }

    #[test]
    fn factory_creates_mistral() {
        let config = ProviderConfig {
            api_key: Some("test-key".to_string()),
            workspace_path: Some(PathBuf::from("/tmp")),
            ..Default::default()
        };
        let result = ProviderFactory::create("mistral", config);
        assert!(result.is_ok());
        assert_eq!(result.unwrap().name(), "mistral");
    }

    #[test]
    fn factory_creates_deepseek() {
        let config = ProviderConfig {
            api_key: Some("test-key".to_string()),
            workspace_path: Some(PathBuf::from("/tmp")),
            ..Default::default()
        };
        let result = ProviderFactory::create("deepseek", config);
        assert!(result.is_ok());
        assert_eq!(result.unwrap().name(), "deepseek");
    }

    #[test]
    fn factory_creates_fireworks() {
        let config = ProviderConfig {
            api_key: Some("fw_test".to_string()),
            workspace_path: Some(PathBuf::from("/tmp")),
            ..Default::default()
        };
        let result = ProviderFactory::create("fireworks", config);
        assert!(result.is_ok());
        assert_eq!(result.unwrap().name(), "fireworks");
    }

    #[test]
    fn factory_creates_xai() {
        let config = ProviderConfig {
            api_key: Some("xai_test".to_string()),
            workspace_path: Some(PathBuf::from("/tmp")),
            ..Default::default()
        };
        let result = ProviderFactory::create("xai", config);
        assert!(result.is_ok());
        assert_eq!(result.unwrap().name(), "xai");
    }

    #[cfg(feature = "bedrock")]
    #[test]
    fn factory_creates_bedrock() {
        let config = ProviderConfig {
            api_key: Some("AKIATEST".to_string()),
            workspace_path: Some(PathBuf::from("/tmp")),
            ..Default::default()
        };
        let result = ProviderFactory::create("bedrock", config);
        assert!(result.is_ok());
        assert_eq!(result.unwrap().name(), "bedrock");
    }

    #[cfg(feature = "bedrock")]
    #[test]
    fn model_from_tier_bedrock() {
        assert_eq!(
            model_from_tier("bedrock", ModelTier::Standard),
            "us.anthropic.claude-sonnet-4-6"
        );
        assert_eq!(
            model_from_tier("bedrock", ModelTier::Flagship),
            "us.anthropic.claude-opus-4-7"
        );
    }

    #[test]
    fn factory_compat_providers_use_custom_base_url() {
        let config = ProviderConfig {
            api_key: Some("test".to_string()),
            base_url: Some("https://my-proxy.example.com/v1".to_string()),
            workspace_path: Some(PathBuf::from("/tmp")),
            ..Default::default()
        };
        let result = ProviderFactory::create("groq", config);
        assert!(result.is_ok());
    }

    #[test]
    fn model_from_tier_compat_providers() {
        assert_eq!(
            model_from_tier("groq", ModelTier::Standard),
            "openai/gpt-oss-120b"
        );
        assert_eq!(
            model_from_tier("groq", ModelTier::Flagship),
            "openai/gpt-oss-120b"
        );
        assert_eq!(
            model_from_tier("mistral", ModelTier::Standard),
            "mistral-small-latest"
        );
        assert_eq!(
            model_from_tier("mistral", ModelTier::Flagship),
            "mistral-large-latest"
        );
        assert_eq!(
            model_from_tier("deepseek", ModelTier::Standard),
            "deepseek-flash"
        );
        assert_eq!(
            model_from_tier("deepseek", ModelTier::Flagship),
            "deepseek-v4-pro"
        );
        assert_eq!(model_from_tier("xai", ModelTier::Standard), "grok-4.3");
        assert_eq!(model_from_tier("xai", ModelTier::Flagship), "grok-4.7");
    }

    #[tokio::test]
    async fn the_openai_api_override_reaches_the_provider() {
        // Kept on Chat Completions, OpenAI's own host refuses a Responses-only
        // model with tools before sending anything.
        let ws = tempfile::tempdir().unwrap();
        let cfg = ProviderConfig {
            api_key: Some("k".into()),
            model: Some("gpt-6.2-sol".into()),
            workspace_path: Some(ws.path().to_path_buf()),
            openai_api: Some(crate::openai::OpenAiApi::ChatCompletions),
            ..Default::default()
        };
        let p = ProviderFactory::create("openai", cfg).unwrap();
        let err = p
            .complete(&kernex_core::context::Context::new("hi"))
            .await
            .unwrap_err()
            .to_string();
        assert!(err.contains("set to Chat Completions"), "{err}");
    }

    #[tokio::test]
    async fn compatible_providers_stay_on_chat_completions_whatever_the_host() {
        // Pointed at OpenAI's own host, each one still uses Chat Completions,
        // so a Responses-only model with tools is refused before sending.
        for name in ["groq", "mistral", "deepseek", "fireworks", "xai"] {
            let ws = tempfile::tempdir().unwrap();
            let cfg = ProviderConfig {
                api_key: Some("k".into()),
                base_url: Some("https://api.openai.com/v1".into()),
                model: Some("gpt-6.2-sol".into()),
                workspace_path: Some(ws.path().to_path_buf()),
                ..Default::default()
            };
            let p = ProviderFactory::create(name, cfg).unwrap();
            let err = p
                .complete(&kernex_core::context::Context::new("hi"))
                .await
                .unwrap_err()
                .to_string();
            assert!(err.contains(&format!("{name}: gpt-6.2-sol")), "{err}");
            assert!(err.contains("set to Chat Completions"), "{err}");
        }
    }
}
