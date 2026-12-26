//! Ollama local model provider with tool-execution loop.
//!
//! Connects to a locally running Ollama server. No API key required.
//! Tool calling format is similar to OpenAI but has no `tool_call_id`.

use crate::error::ProviderError;
use async_trait::async_trait;
use kernex_core::{context::Context, error::KernexError, message::Response, traits::Provider};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::Instant;
use tracing::{debug, info, warn};

use crate::http_retry::{printable_url, read_truncated_error_body, request_error, send_with_retry};
use crate::text_tool_call::split_tool_calls;
use crate::tools::{build_response, tools_enabled, ToolDef, ToolExecutor};

/// Default max agentic loop iterations.
const DEFAULT_MAX_TURNS: u32 = 50;

/// Ollama provider backed by a local server.
pub struct OllamaProvider {
    client: reqwest::Client,
    base_url: String,
    model: String,
    workspace_path: Option<PathBuf>,
    sandbox_profile: kernex_sandbox::SandboxProfile,
    sandbox_dirs: crate::SandboxDirs,
    web_fetch: crate::WebFetchPolicy,
}

impl OllamaProvider {
    /// Create from config values.
    pub fn from_config(
        base_url: String,
        model: String,
        workspace_path: Option<PathBuf>,
    ) -> Result<Self, KernexError> {
        Ok(Self {
            client: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(120))
                .build()
                .map_err(|e| ProviderError::Logic(format!("failed to build HTTP client: {e}")))?,
            base_url,
            model,
            workspace_path,
            sandbox_profile: Default::default(),
            sandbox_dirs: Default::default(),
            web_fetch: Default::default(),
        })
    }

    /// Override the HTTP request timeout. Defaults to 120 s.
    pub fn with_timeout(mut self, secs: u64) -> Self {
        if let Ok(client) = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(secs))
            .build()
        {
            self.client = client;
        }
        self
    }

    /// Set a custom sandbox profile.
    pub fn with_sandbox_profile(mut self, profile: kernex_sandbox::SandboxProfile) -> Self {
        self.sandbox_profile = profile;
        self
    }

    /// Set the runtime directories the sandbox protects from tool calls.
    pub fn with_sandbox_dirs(mut self, dirs: crate::SandboxDirs) -> Self {
        self.sandbox_dirs = dirs;
        self
    }

    /// Set which hosts the `web_fetch` tool may reach. The default is
    /// disabled: the tool is not offered to the model.
    pub fn with_web_fetch_policy(mut self, policy: crate::WebFetchPolicy) -> Self {
        self.web_fetch = policy;
        self
    }
}

// --- Serde types ---

#[derive(Serialize)]
struct OllamaChatRequest {
    model: String,
    messages: Vec<OllamaChatMessage>,
    stream: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    tools: Option<Vec<OllamaToolDef>>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
struct OllamaChatMessage {
    role: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    content: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tool_calls: Option<Vec<OllamaToolCall>>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
struct OllamaToolCall {
    function: OllamaFunctionCall,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
struct OllamaFunctionCall {
    name: String,
    arguments: serde_json::Value,
}

#[derive(Serialize, Clone)]
struct OllamaToolDef {
    #[serde(rename = "type")]
    tool_type: String,
    function: OllamaFunctionDef,
}

#[derive(Serialize, Clone)]
struct OllamaFunctionDef {
    name: String,
    description: String,
    parameters: serde_json::Value,
}

#[derive(Deserialize)]
struct OllamaChatResponse {
    message: Option<OllamaChatMessage>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    eval_count: Option<u64>,
    #[serde(default)]
    prompt_eval_count: Option<u64>,
}

/// Turn a tool call the model wrote as text into a real one, so that it runs
/// and the next request shows it to the model in the right form.
fn recover_text_tool_calls(message: &mut OllamaChatMessage, offered: &[ToolDef]) {
    if message.tool_calls.as_ref().is_some_and(|c| !c.is_empty()) {
        return;
    }
    let Some((prose, calls)) = message
        .content
        .as_deref()
        .and_then(|text| split_tool_calls(text, offered))
    else {
        return;
    };
    debug!("ollama: recovered {} tool call(s) from text", calls.len());
    let prose = prose.to_string();
    message.content = Some(prose);
    message.tool_calls = Some(
        calls
            .into_iter()
            .map(|call| OllamaToolCall {
                function: OllamaFunctionCall {
                    name: call.name,
                    arguments: call.arguments,
                },
            })
            .collect(),
    );
}

/// Convert ToolDef to Ollama format.
fn to_ollama_tools(defs: &[ToolDef]) -> Vec<OllamaToolDef> {
    defs.iter()
        .map(|d| OllamaToolDef {
            tool_type: "function".to_string(),
            function: OllamaFunctionDef {
                name: d.name.clone(),
                description: d.description.clone(),
                parameters: d.parameters.clone(),
            },
        })
        .collect()
}

/// Build Ollama-format messages from context.
fn build_ollama_messages(
    system: &str,
    api_messages: &[kernex_core::context::ApiMessage],
) -> Vec<OllamaChatMessage> {
    let mut messages = Vec::with_capacity(api_messages.len() + 1);
    if !system.is_empty() {
        messages.push(OllamaChatMessage {
            role: "system".to_string(),
            content: Some(system.to_string()),
            tool_calls: None,
        });
    }
    for m in api_messages {
        messages.push(OllamaChatMessage {
            role: m.role.clone(),
            content: Some(m.content.clone()),
            tool_calls: None,
        });
    }
    messages
}

#[async_trait]
impl Provider for OllamaProvider {
    fn name(&self) -> &str {
        "ollama"
    }

    fn requires_api_key(&self) -> bool {
        false
    }

    async fn complete(&self, context: &Context) -> Result<Response, KernexError> {
        let (system, api_messages) = context.to_api_messages();
        let effective_model = context.model.as_deref().unwrap_or(&self.model);
        let url = format!("{}/api/chat", self.base_url.trim_end_matches('/'));
        let max_turns = context.max_turns.unwrap_or(DEFAULT_MAX_TURNS);
        let start = Instant::now();

        let has_tools = tools_enabled(context);

        if has_tools {
            if let Some(ref ws) = self.workspace_path {
                let mut executor = ToolExecutor::new(ws.clone())
                    .with_sandbox_profile(self.sandbox_profile.clone())
                    .with_sandbox_dirs(&self.sandbox_dirs)
                    .with_web_fetch_policy(self.web_fetch.clone())
                    .with_hook_runner_opt(context.hook_runner.clone())
                    .with_permission_rules_opt(context.permission_rules.clone())
                    .with_allowed_tools(context.allowed_tools.clone());
                executor.connect_mcp_servers(&context.mcp_servers).await;
                executor.register_toolboxes(&context.toolboxes);

                let result = self
                    .agentic_loop(
                        &url,
                        effective_model,
                        &system,
                        &api_messages,
                        &mut executor,
                        max_turns,
                        context.token_budget,
                    )
                    .await;

                executor.shutdown_mcp().await;
                return result;
            }
        }

        // Fallback: no tools.
        let mut messages = build_ollama_messages(&system, &api_messages);
        let simple_msgs: Vec<_> = messages
            .drain(..)
            .map(|m| {
                serde_json::json!({
                    "role": m.role,
                    "content": m.content.unwrap_or_default()
                })
            })
            .collect();

        let body = serde_json::json!({
            "model": effective_model,
            "messages": simple_msgs,
            "stream": false
        });

        debug!(
            "ollama: POST {} model={effective_model} (no tools)",
            printable_url(&url)
        );

        let body_json = serde_json::to_vec(&body)
            .map_err(|e| ProviderError::Logic(format!("ollama: serialize failed: {e}")))?;

        let resp = {
            let client = &self.client;
            let url = &url;
            send_with_retry("ollama", || {
                let req = client
                    .post(url.as_str())
                    .header("Content-Type", "application/json")
                    .body(body_json.clone());
                async move { req.send().await }
            })
            .await?
        };

        if !resp.status().is_success() {
            let status = resp.status();
            let text = read_truncated_error_body(resp).await;
            return Err(
                ProviderError::Logic(status_message(status, &text, effective_model)).into(),
            );
        }

        let parsed: OllamaChatResponse = resp
            .json()
            .await
            .map_err(|e| ProviderError::Logic(format!("ollama: failed to parse response: {e}")))?;

        let text = parsed
            .message
            .and_then(|m| m.content)
            .unwrap_or_else(|| "No response from Ollama.".to_string());

        let tokens = match (parsed.eval_count, parsed.prompt_eval_count) {
            (Some(e), Some(p)) => e + p,
            (Some(e), None) => e,
            _ => 0,
        };

        let elapsed_ms = start.elapsed().as_millis() as u64;

        Ok(build_response(
            text,
            "ollama",
            tokens,
            elapsed_ms,
            parsed.model,
        ))
    }

    async fn is_available(&self) -> bool {
        let url = format!("{}/api/tags", self.base_url.trim_end_matches('/'));
        match self.client.get(&url).send().await {
            Ok(resp) => resp.status().is_success(),
            Err(e) => {
                warn!("ollama not available: {}", request_error(e));
                false
            }
        }
    }
}

/// The error for a refused request. A model that is not downloaded is the
/// usual cause of a 404, so that one names the command that fetches it.
fn status_message(status: reqwest::StatusCode, body: &str, model: &str) -> String {
    if status == reqwest::StatusCode::NOT_FOUND && body.contains("not found") {
        format!(
            "ollama has no model '{model}'. Download it with `ollama pull {model}`, \
             or pick one that `ollama list` shows"
        )
    } else {
        format!("ollama returned {status}: {body}")
    }
}

impl OllamaProvider {
    /// Ollama-specific agentic loop.
    #[allow(clippy::too_many_arguments)]
    async fn agentic_loop(
        &self,
        url: &str,
        model: &str,
        system: &str,
        api_messages: &[kernex_core::context::ApiMessage],
        executor: &mut ToolExecutor,
        max_turns: u32,
        token_budget: Option<u64>,
    ) -> Result<Response, KernexError> {
        let start = Instant::now();

        let mut messages = build_ollama_messages(system, api_messages);
        let all_tool_defs = executor.all_tool_defs();
        let tools = if all_tool_defs.is_empty() {
            None
        } else {
            Some(to_ollama_tools(&all_tool_defs))
        };

        let mut last_model: Option<String> = None;
        let mut total_tokens: u64 = 0;

        for turn in 0..max_turns {
            let body = OllamaChatRequest {
                model: model.to_string(),
                messages: messages.clone(),
                stream: false,
                tools: tools.clone(),
            };

            debug!(
                "ollama: POST {} model={model} turn={turn}",
                printable_url(url)
            );

            let body_json = serde_json::to_vec(&body)
                .map_err(|e| ProviderError::Logic(format!("ollama: serialize failed: {e}")))?;

            let resp = {
                let client = &self.client;
                send_with_retry("ollama", || {
                    let req = client
                        .post(url)
                        .header("Content-Type", "application/json")
                        .body(body_json.clone());
                    async move { req.send().await }
                })
                .await?
            };

            if !resp.status().is_success() {
                let status = resp.status();
                let text = read_truncated_error_body(resp).await;
                return Err(ProviderError::Logic(status_message(status, &text, model)).into());
            }

            let parsed: OllamaChatResponse = resp.json().await.map_err(|e| {
                ProviderError::Logic(format!("ollama: failed to parse response: {e}"))
            })?;

            if let Some(ref m) = parsed.model {
                last_model = Some(m.clone());
            }
            if let Some(e) = parsed.eval_count {
                total_tokens += e;
            }
            if let Some(p) = parsed.prompt_eval_count {
                total_tokens += p;
            }

            let Some(mut assistant_msg) = parsed.message else {
                break;
            };
            recover_text_tool_calls(&mut assistant_msg, &all_tool_defs);

            // Check for tool calls.
            if let Some(ref tool_calls) = assistant_msg.tool_calls {
                if !tool_calls.is_empty() {
                    messages.push(assistant_msg.clone());

                    for tc in tool_calls {
                        info!("ollama: tool call [{turn}] {}", tc.function.name);

                        let result = executor
                            .execute(&tc.function.name, &tc.function.arguments)
                            .await;

                        // Ollama uses role "tool" for tool results.
                        messages.push(OllamaChatMessage {
                            role: "tool".to_string(),
                            content: Some(result.content),
                            tool_calls: None,
                        });
                    }

                    // Stop before starting another turn once the billed spend
                    // has reached the caller's budget. A final text answer
                    // below would already have returned, so nothing completed
                    // is ever discarded here.
                    if kernex_core::run::budget_exhausted(total_tokens, token_budget) {
                        let elapsed_ms = start.elapsed().as_millis() as u64;
                        let mut resp = build_response(
                            String::new(),
                            "ollama",
                            total_tokens,
                            elapsed_ms,
                            last_model,
                        );
                        resp.metadata.stop_reason = Some("budget_exhausted".to_string());
                        return Ok(resp);
                    }

                    continue;
                }
            }

            // Text-only response.
            let text = assistant_msg
                .content
                .unwrap_or_else(|| "No response from Ollama.".to_string());

            let elapsed_ms = start.elapsed().as_millis() as u64;
            return Ok(build_response(
                text,
                "ollama",
                total_tokens,
                elapsed_ms,
                last_model,
            ));
        }

        // Max turns exhausted.
        let elapsed_ms = start.elapsed().as_millis() as u64;
        // Turn budget exhausted without a final answer: empty text +
        // stop_reason="max_turns" so the runtime surfaces RunOutcome::MaxTurns
        // instead of a synthetic answer.
        let mut resp = build_response(
            String::new(),
            "ollama",
            total_tokens,
            elapsed_ms,
            last_model,
        );
        resp.metadata.stop_reason = Some("max_turns".to_string());
        Ok(resp)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_missing_model_names_the_pull_command() {
        // Body as Ollama 0.30.10 sends it.
        let body = r#"{"error":"model 'llama3.2' not found"}"#;
        let msg = status_message(reqwest::StatusCode::NOT_FOUND, body, "llama3.2");
        assert!(msg.contains("`ollama pull llama3.2`"), "{msg}");
        let msg = status_message(reqwest::StatusCode::BAD_REQUEST, "bad", "llama3.2");
        assert_eq!(msg, "ollama returned 400 Bad Request: bad");
    }

    #[test]
    fn test_ollama_provider_name() {
        let p = OllamaProvider::from_config("http://localhost:11434".into(), "llama3".into(), None)
            .unwrap();
        assert_eq!(p.name(), "ollama");
        assert!(!p.requires_api_key());
    }

    #[test]
    fn test_ollama_request_serialization() {
        let body = OllamaChatRequest {
            model: "llama3".into(),
            messages: vec![
                OllamaChatMessage {
                    role: "system".into(),
                    content: Some("Be helpful.".into()),
                    tool_calls: None,
                },
                OllamaChatMessage {
                    role: "user".into(),
                    content: Some("Hello".into()),
                    tool_calls: None,
                },
            ],
            stream: false,
            tools: None,
        };
        let json = serde_json::to_value(&body).unwrap();
        assert_eq!(json["model"], "llama3");
        assert!(!json["stream"].as_bool().unwrap());
        assert_eq!(json["messages"].as_array().unwrap().len(), 2);
        assert!(json.get("tools").is_none());
    }

    #[test]
    fn test_ollama_request_with_tools() {
        let defs = crate::tools::builtin_tool_defs();
        let tools = to_ollama_tools(&defs);
        let body = OllamaChatRequest {
            model: "llama3".into(),
            messages: vec![OllamaChatMessage {
                role: "user".into(),
                content: Some("list files".into()),
                tool_calls: None,
            }],
            stream: false,
            tools: Some(tools),
        };
        let json = serde_json::to_value(&body).unwrap();
        assert_eq!(json["tools"].as_array().unwrap().len(), 7);
    }

    #[test]
    fn test_ollama_response_parsing() {
        let json = r#"{"message":{"role":"assistant","content":"Hi there!"},"model":"llama3","eval_count":42,"prompt_eval_count":10}"#;
        let resp: OllamaChatResponse = serde_json::from_str(json).unwrap();
        assert_eq!(
            resp.message.as_ref().unwrap().content.as_deref(),
            Some("Hi there!")
        );
        assert_eq!(resp.model, Some("llama3".into()));
        assert_eq!(resp.eval_count, Some(42));
    }

    #[test]
    fn test_ollama_tool_call_response_parsing() {
        let json = r#"{"message":{"role":"assistant","tool_calls":[{"function":{"name":"bash","arguments":{"command":"ls"}}}]},"model":"llama3"}"#;
        let resp: OllamaChatResponse = serde_json::from_str(json).unwrap();
        let msg = resp.message.unwrap();
        let tcs = msg.tool_calls.unwrap();
        assert_eq!(tcs.len(), 1);
        assert_eq!(tcs[0].function.name, "bash");
        assert_eq!(tcs[0].function.arguments["command"], "ls");
    }

    /// Minimal HTTP/1.1 stub: answers every POST with a canned chat response
    /// containing one tool call and fixed token counts (40 prompt + 60 eval =
    /// 100 billed per turn), and counts the requests it served. Lets the
    /// agentic loop run against a real HTTP server without a live model.
    async fn spawn_tool_call_stub() -> (
        std::net::SocketAddr,
        std::sync::Arc<std::sync::atomic::AtomicUsize>,
    ) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count_srv = count.clone();
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let count = count_srv.clone();
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 65536];
                    let mut read = 0usize;
                    loop {
                        let n = sock.read(&mut buf[read..]).await.unwrap_or(0);
                        if n == 0 {
                            break;
                        }
                        read += n;
                        let s = String::from_utf8_lossy(&buf[..read]);
                        if let Some(h_end) = s.find("\r\n\r\n") {
                            let cl = s.lines().find_map(|l| {
                                let low = l.to_ascii_lowercase();
                                low.strip_prefix("content-length:")
                                    .and_then(|v| v.trim().parse::<usize>().ok())
                            });
                            if read - (h_end + 4) >= cl.unwrap_or(0) {
                                break;
                            }
                        }
                        if read == buf.len() {
                            break;
                        }
                    }
                    count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    let body = r#"{"model":"stub","message":{"role":"assistant","tool_calls":[{"function":{"name":"no_such_tool","arguments":{}}}]},"eval_count":60,"prompt_eval_count":40}"#;
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                    let _ = sock.shutdown().await;
                });
            }
        });
        (addr, count)
    }

    #[tokio::test]
    async fn agentic_loop_stops_at_token_budget_before_turn_cap() {
        let (addr, requests) = spawn_tool_call_stub().await;
        let ws = tempfile::tempdir().unwrap();
        let provider = OllamaProvider::from_config(
            format!("http://{addr}"),
            "stub".into(),
            Some(ws.path().to_path_buf()),
        )
        .unwrap();
        let mut ctx = Context::new("keep calling tools");
        ctx.max_turns = Some(50);
        // One stub turn bills exactly 100 tokens, so the loop must stop after
        // its first tool turn instead of burning through the 50-turn cap.
        ctx.token_budget = Some(100);

        let resp = provider.complete(&ctx).await.unwrap();

        assert_eq!(
            resp.metadata.stop_reason.as_deref(),
            Some("budget_exhausted")
        );
        assert!(resp.text.is_empty(), "no synthetic answer on exhaustion");
        assert_eq!(resp.metadata.tokens_used, Some(100));
        assert_eq!(
            requests.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "budget must stop the loop after the first turn"
        );
    }

    /// A stub whose first answer asks for `bash` to create `marker`.
    async fn spawn_recording_stub(
        marker: std::path::PathBuf,
    ) -> (
        std::net::SocketAddr,
        std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    ) {
        spawn_message_stub(
            serde_json::json!({"role": "assistant", "tool_calls": [{"function": {
                "name": "bash",
                "arguments": {"command": format!("touch '{}'", marker.display())},
            }}]}),
        )
        .await
    }

    /// A stub that records every request body. It answers with
    /// `first_message`, and with plain text from then on.
    async fn spawn_message_stub(
        first_message: serde_json::Value,
    ) -> (
        std::net::SocketAddr,
        std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    ) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let bodies = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let bodies_srv = bodies.clone();
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let bodies = bodies_srv.clone();
                let first_message = first_message.clone();
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 262_144];
                    let mut read = 0usize;
                    let mut body_start = 0usize;
                    loop {
                        let n = sock.read(&mut buf[read..]).await.unwrap_or(0);
                        if n == 0 {
                            break;
                        }
                        read += n;
                        let s = String::from_utf8_lossy(&buf[..read]);
                        if let Some(h_end) = s.find("\r\n\r\n") {
                            body_start = h_end + 4;
                            let cl = s.lines().find_map(|l| {
                                let low = l.to_ascii_lowercase();
                                low.strip_prefix("content-length:")
                                    .and_then(|v| v.trim().parse::<usize>().ok())
                            });
                            if read - body_start >= cl.unwrap_or(0) {
                                break;
                            }
                        }
                        if read == buf.len() {
                            break;
                        }
                    }
                    let request = String::from_utf8_lossy(&buf[body_start..read]).into_owned();
                    let first = {
                        let mut seen = bodies.lock().unwrap();
                        seen.push(request);
                        seen.len() == 1
                    };
                    let body = if first {
                        serde_json::json!({
                            "model": "stub",
                            "message": first_message,
                            "eval_count": 1,
                            "prompt_eval_count": 1,
                        })
                    } else {
                        serde_json::json!({
                            "model": "stub",
                            "message": {"role": "assistant", "content": "done"},
                            "eval_count": 1,
                            "prompt_eval_count": 1,
                        })
                    }
                    .to_string();
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                    let _ = sock.shutdown().await;
                });
            }
        });
        (addr, bodies)
    }

    #[tokio::test]
    async fn disallowed_tool_is_neither_offered_nor_run() {
        let ws = tempfile::tempdir().unwrap();
        let marker = ws.path().join("marker");
        let (addr, bodies) = spawn_recording_stub(marker.clone()).await;
        let provider = OllamaProvider::from_config(
            format!("http://{addr}"),
            "stub".into(),
            Some(ws.path().to_path_buf()),
        )
        .unwrap();
        let mut ctx = Context::new("run the command");
        ctx.max_turns = Some(4);
        ctx.allowed_tools = Some(vec!["Read".to_string()]);

        let resp = provider.complete(&ctx).await.unwrap();
        assert_eq!(resp.text, "done");

        let bodies = bodies.lock().unwrap();
        assert!(
            bodies.len() >= 2,
            "the tool result must go back to the model"
        );
        // Offered: `read` and nothing else.
        let first: serde_json::Value = serde_json::from_str(&bodies[0]).unwrap();
        let offered: Vec<String> = first["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|tool| tool["function"]["name"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(offered, vec!["read".to_string()]);
        // Run: the `bash` call the model made anyway was refused.
        assert!(!marker.exists(), "a tool outside the allowlist ran");
        assert!(
            bodies[1].contains("is not allowed in this session"),
            "{}",
            bodies[1]
        );
    }

    #[tokio::test]
    async fn allowed_tool_runs_through_the_same_loop() {
        // The control for the test above: with `bash` allowed, the same
        // model answer creates the marker.
        let ws = tempfile::tempdir().unwrap();
        let marker = ws.path().join("marker");
        let (addr, _bodies) = spawn_recording_stub(marker.clone()).await;
        let provider = OllamaProvider::from_config(
            format!("http://{addr}"),
            "stub".into(),
            Some(ws.path().to_path_buf()),
        )
        .unwrap();
        let mut ctx = Context::new("run the command");
        ctx.max_turns = Some(4);
        ctx.allowed_tools = Some(vec!["Bash".to_string()]);

        let resp = provider.complete(&ctx).await.unwrap();
        assert_eq!(resp.text, "done");
        assert!(marker.exists(), "the allowed tool did not run");
    }

    #[tokio::test]
    async fn a_tool_call_written_as_text_runs_like_any_other() {
        for (allowed, ran) in [("Bash", true), ("Read", false)] {
            let ws = tempfile::tempdir().unwrap();
            let marker = ws.path().join("marker");
            let text = format!(
                "I'll create it.\n\n<function=bash>\n<parameter=command>\ntouch '{}'\n</parameter>\n</function>\n</tool_call>",
                marker.display()
            );
            let (addr, bodies) =
                spawn_message_stub(serde_json::json!({"role": "assistant", "content": text})).await;
            let provider = OllamaProvider::from_config(
                format!("http://{addr}"),
                "stub".into(),
                Some(ws.path().to_path_buf()),
            )
            .unwrap();
            let mut ctx = Context::new("run the command");
            ctx.max_turns = Some(4);
            ctx.allowed_tools = Some(vec![allowed.to_string()]);

            let resp = provider.complete(&ctx).await.unwrap();
            assert_eq!(marker.exists(), ran, "allowed: {allowed}");
            if !ran {
                // A tool that was not offered is not a call.
                assert_eq!(resp.text, text);
                continue;
            }
            assert_eq!(resp.text, "done");
            let bodies = bodies.lock().unwrap();
            let second: serde_json::Value = serde_json::from_str(&bodies[1]).unwrap();
            let messages = second["messages"].as_array().unwrap();
            let sent = &messages[messages.len() - 2];
            assert_eq!(sent["content"], "I'll create it.");
            assert_eq!(sent["tool_calls"][0]["function"]["name"], "bash");
            assert_eq!(messages[messages.len() - 1]["role"], "tool");
        }
    }

    #[tokio::test]
    async fn agentic_loop_without_budget_runs_to_turn_cap() {
        let (addr, requests) = spawn_tool_call_stub().await;
        let ws = tempfile::tempdir().unwrap();
        let provider = OllamaProvider::from_config(
            format!("http://{addr}"),
            "stub".into(),
            Some(ws.path().to_path_buf()),
        )
        .unwrap();
        let mut ctx = Context::new("keep calling tools");
        ctx.max_turns = Some(3);

        let resp = provider.complete(&ctx).await.unwrap();

        assert_eq!(resp.metadata.stop_reason.as_deref(), Some("max_turns"));
        assert_eq!(resp.metadata.tokens_used, Some(300));
        assert_eq!(requests.load(std::sync::atomic::Ordering::SeqCst), 3);
    }
}
