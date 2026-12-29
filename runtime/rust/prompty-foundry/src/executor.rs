//! Foundry/Azure OpenAI executor — sends requests to Azure OpenAI endpoints.
//!
//! Reuses OpenAI wire format helpers from `prompty-openai`, but constructs
//! Azure-specific URLs and uses Azure authentication (API key with `api-key`
//! header, or Foundry connection for Entra ID).

use async_trait::async_trait;
use serde_json::Value;
use std::sync::LazyLock;

use prompty::interfaces::{Executor, InvokerError};
use prompty::model::Agent;
use prompty::types::Message;

use prompty_openai::wire;

use crate::auth::{connection_api_key, connection_bearer_token};

/// Shared HTTP client — reuses connection pool across requests.
static HTTP_CLIENT: LazyLock<reqwest::Client> = LazyLock::new(reqwest::Client::new);

/// Default Azure OpenAI API version.
const DEFAULT_API_VERSION: &str = "2025-04-01-preview";

/// Foundry/Azure OpenAI executor implementing the `Executor` trait.
///
/// Supports two connection kinds:
/// - `ApiKey`: Uses the `api-key` header for authentication
/// - `Foundry`: Uses the Foundry endpoint (Entra ID auth, when available)
///
/// Falls back to API key auth when no explicit connection is configured.
pub struct FoundryExecutor;

#[async_trait]
impl Executor for FoundryExecutor {
    async fn execute(&self, agent: &Agent, messages: &[Message]) -> Result<Value, InvokerError> {
        let api_type = prompty::model_access::model_api_type(&agent.model);
        prompty::model_selection::select_model_id(agent, &api_type)?;

        let body = build_request_body(agent, messages, &api_type)?;
        let response = send_request(agent, &api_type, &body).await?;

        let result: Value = response
            .json()
            .await
            .map_err(|e| InvokerError::Execute(format!("Failed to parse response: {e}").into()))?;

        Ok(result)
    }

    fn format_tool_messages(
        &self,
        raw_response: &Value,
        tool_calls: &[prompty::types::ToolCall],
        tool_results: &[String],
        _text_content: Option<&str>,
    ) -> Vec<Message> {
        if raw_response.get("object").and_then(Value::as_str) == Some("response") {
            wire::format_responses_tool_messages(raw_response, tool_calls, tool_results)
        } else {
            wire::format_tool_messages(tool_calls, tool_results)
        }
    }

    fn format_stream_tool_messages(
        &self,
        raw_chunks: &[Value],
        tool_calls: &[prompty::types::ToolCall],
        tool_results: &[String],
        _text_content: Option<&str>,
    ) -> Vec<Message> {
        if raw_chunks.iter().any(|chunk| {
            chunk
                .get("type")
                .and_then(Value::as_str)
                .is_some_and(|event_type| event_type.starts_with("response."))
        }) {
            wire::format_stream_responses_tool_messages(raw_chunks, tool_calls, tool_results)
        } else {
            wire::format_tool_messages(tool_calls, tool_results)
        }
    }

    async fn execute_stream(
        &self,
        agent: &Agent,
        messages: &[Message],
    ) -> Result<std::pin::Pin<Box<dyn futures::Stream<Item = Value> + Send>>, InvokerError> {
        let api_type = prompty::model_access::model_api_type(&agent.model);
        prompty::model_selection::select_model_id(agent, &api_type)?;
        if !matches!(api_type.as_str(), "chat" | "agent" | "responses") {
            return Err(InvokerError::Execute(
                format!(
                    "Foundry streaming only supports apiType 'chat' or 'responses', got: {api_type}"
                )
                .into(),
            ));
        }

        let mut body = build_request_body(agent, messages, &api_type)?;
        // Force stream: true; for chat, also request terminal usage so the
        // done event reports token counts (Azure omits usage otherwise).
        wire::enable_streaming(&mut body, &api_type);

        let response = send_request(agent, &api_type, &body).await?;

        // Reuse OpenAI SSE parser — Azure uses the same SSE format
        let byte_stream = response.bytes_stream();
        Ok(Box::pin(FoundrySseParser::new(byte_stream)))
    }
}

/// Build the OpenAI-compatible request body for the given API type.
fn build_request_body(
    agent: &Agent,
    messages: &[Message],
    api_type: &str,
) -> Result<Value, InvokerError> {
    Ok(match api_type {
        "chat" | "agent" => wire::build_chat_args(agent, messages)?,
        "responses" => wire::build_responses_args(agent, messages)?,
        "embedding" => wire::build_embedding_args(agent, messages)?,
        "image" => wire::build_image_args(agent, messages)?,
        other => {
            return Err(InvokerError::Execute(
                format!("Unsupported apiType: {other}").into(),
            ));
        }
    })
}

/// POST `body` to the Azure endpoint for `api_type`, mapping HTTP failures.
async fn send_request(
    agent: &Agent,
    api_type: &str,
    body: &Value,
) -> Result<reqwest::Response, InvokerError> {
    let (url, auth_header) = build_azure_request(agent, api_type).await?;

    let response = HTTP_CLIENT
        .post(&url)
        .header(auth_header.0, auth_header.1)
        .header("Content-Type", "application/json")
        .json(body)
        .send()
        .await
        .map_err(|e| InvokerError::Execute(format!("HTTP request failed: {e}").into()))?;

    if !response.status().is_success() {
        let status = response.status();
        let body_text = response
            .text()
            .await
            .unwrap_or_else(|_| "unable to read body".to_string());
        return Err(InvokerError::http_status_error(
            status.as_u16(),
            format!("Azure OpenAI API error (HTTP {status}): {body_text}"),
        ));
    }

    Ok(response)
}
// ---------------------------------------------------------------------------
// URL construction and auth
// ---------------------------------------------------------------------------

/// Resolve the effective connection — if `kind == "reference"`, look up the
/// named connection from the registry. Otherwise return the connection as-is.
fn resolve_connection(
    agent: &Agent,
) -> Result<std::borrow::Cow<'_, serde_json::Value>, InvokerError> {
    let conn = match agent.model.get("connection") {
        Some(conn) => conn,
        None => return Ok(std::borrow::Cow::Owned(serde_json::Value::Null)),
    };
    let kind = conn.get("kind").and_then(|k| k.as_str()).unwrap_or("");

    if kind == "reference" {
        let name = conn.get("name").and_then(|n| n.as_str()).ok_or_else(|| {
            InvokerError::Execute(
                "Reference connection missing 'name' field"
                    .to_string()
                    .into(),
            )
        })?;

        let resolved =
            prompty::connections::with_connection::<serde_json::Value, _>(name, |c| c.clone())
                .map_err(|e| InvokerError::Execute(e.into()))?;

        Ok(std::borrow::Cow::Owned(resolved))
    } else {
        Ok(std::borrow::Cow::Borrowed(conn))
    }
}

/// Returns `(url, (header_name, header_value))` for the Azure OpenAI request.
async fn build_azure_request(
    agent: &Agent,
    api_type: &str,
) -> Result<(String, (&'static str, String)), InvokerError> {
    let endpoint = get_endpoint(agent)?;
    let deployment = get_deployment(agent, api_type)?;

    let path = match api_type {
        "chat" | "agent" => "chat/completions",
        "responses" => "responses",
        "embedding" => "embeddings",
        "image" => "images/generations",
        other => {
            return Err(InvokerError::Execute(
                format!("Unsupported apiType for Azure: {other}").into(),
            ));
        }
    };

    let conn = resolve_connection(agent)?;
    let kind = conn.get("kind").and_then(|v| v.as_str()).unwrap_or("");
    let endpoint = endpoint.trim_end_matches('/');
    let url = if kind == "foundry" {
        format!("{endpoint}/{path}")
    } else if api_type == "responses" {
        // The Responses API is not deployment-scoped on Azure: it lives on the
        // OpenAI/v1 surface and takes the deployment name as `model` in the body.
        let base = if endpoint.ends_with("/openai/v1") {
            endpoint.to_string()
        } else {
            format!("{endpoint}/openai/v1")
        };
        format!("{base}/{path}")
    } else {
        let api_version = get_api_version(agent);
        format!("{endpoint}/openai/deployments/{deployment}/{path}?api-version={api_version}")
    };

    let auth_header = get_auth_header(agent).await?;

    Ok((url, auth_header))
}

/// Extract the endpoint URL from the agent's connection configuration.
fn get_endpoint(agent: &Agent) -> Result<String, InvokerError> {
    let conn = resolve_connection(agent)?;
    let kind = conn.get("kind").and_then(|v| v.as_str()).unwrap_or("");

    // Check typed endpoint field
    if let Some(ep) = conn.get("endpoint").and_then(|v| v.as_str())
        && !ep.is_empty()
    {
        return match kind {
            "foundry" => Ok(strip_project_path(ep)),
            _ => Ok(ep.to_string()),
        };
    }

    // Fall back to environment variable
    if let Ok(ep) = std::env::var("AZURE_OPENAI_ENDPOINT")
        && !ep.is_empty()
    {
        return Ok(ep);
    }

    Err(InvokerError::Execute(
        "No Azure OpenAI endpoint found. Set AZURE_OPENAI_ENDPOINT or configure model.connection.endpoint"
            .to_string()
            .into(),
    ))
}

/// Convert a Foundry project endpoint to the OpenAI/v1 base URL.
///
/// Foundry endpoints look like `https://resource.services.ai.azure.com/api/projects/project-name`
/// but the OpenAI/v1 API needs `https://resource.openai.azure.com/openai/v1`.
fn strip_project_path(endpoint: &str) -> String {
    let base = endpoint
        .find("/api/projects")
        .map(|idx| &endpoint[..idx])
        .unwrap_or(endpoint)
        .trim_end_matches('/');

    let Some((scheme, rest)) = base.split_once("://") else {
        return base.to_string();
    };
    let authority = rest.split_once('/').map(|(host, _)| host).unwrap_or(rest);
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) if port.chars().all(|c| c.is_ascii_digit()) => {
            (host.to_string(), format!(":{port}"))
        }
        _ => (authority.to_string(), String::new()),
    };

    let host = host
        .strip_suffix(".services.ai.azure.com")
        .map(|resource| format!("{resource}.openai.azure.com"))
        .unwrap_or(host);

    format!("{scheme}://{host}{port}/openai/v1")
}

/// Extract the deployment name (`model.id`) via the shared selector (spec §7.0).
/// There is no environment-variable or connection fallback.
fn get_deployment(agent: &Agent, api_type: &str) -> Result<String, InvokerError> {
    Ok(prompty::model_selection::select_model_id(agent, api_type)?)
}

/// Get the API version, defaulting to the latest preview.
fn get_api_version(agent: &Agent) -> String {
    // Check model options for custom api version
    if let Some(opts) = &prompty::model_access::model_options(&agent.model)
        && let Some(version) = opts
            .additional_properties
            .get("apiVersion")
            .and_then(|v| v.as_str())
    {
        return version.to_string();
    }

    DEFAULT_API_VERSION.to_string()
}

/// Get the authentication header for the request.
///
/// Returns `(header_name, header_value)`:
/// - API key auth: `("api-key", key)` — Azure uses `api-key` header, not `Authorization: Bearer`
/// - Foundry (Entra ID): `("Authorization", "Bearer <token>")` — requires `entra_id` feature
async fn get_auth_header(agent: &Agent) -> Result<(&'static str, String), InvokerError> {
    let conn = resolve_connection(agent)?;
    let kind = conn.get("kind").and_then(|k| k.as_str()).unwrap_or("");

    let connection_credential = if kind == "foundry" {
        connection_bearer_token(&conn)
    } else {
        connection_api_key(&conn)
    };
    if let Some(key) = connection_credential
        && !key.is_empty()
    {
        return if kind == "foundry" {
            Ok(("Authorization", format!("Bearer {key}")))
        } else {
            Ok(("api-key", key.to_string()))
        };
    }

    if kind == "foundry" {
        if let Ok(key) = std::env::var("AZURE_INFERENCE_CREDENTIAL")
            && !key.is_empty()
        {
            return Ok(("Authorization", format!("Bearer {key}")));
        }
        return get_entra_token().await;
    }

    // Fall back to environment variable for Azure OpenAI API-key connections.
    if let Ok(key) = std::env::var("AZURE_OPENAI_API_KEY")
        && !key.is_empty()
    {
        return Ok(("api-key", key));
    }

    Err(InvokerError::Execute(
        "No Azure API key found. Set AZURE_OPENAI_API_KEY or configure model.connection.apiKey"
            .to_string()
            .into(),
    ))
}

/// Foundry scope for Entra ID tokens.
#[cfg(feature = "entra_id")]
const FOUNDRY_TOKEN_SCOPE: &str = "https://ai.azure.com/.default";

/// Get a bearer token via DeveloperToolsCredential (requires `entra_id` feature).
#[cfg(feature = "entra_id")]
async fn get_entra_token() -> Result<(&'static str, String), InvokerError> {
    use azure_core::credentials::TokenCredential;
    use azure_identity::DeveloperToolsCredential;

    let credential = DeveloperToolsCredential::new(None).map_err(|e| {
        InvokerError::Execute(format!("Failed to create DeveloperToolsCredential: {e}").into())
    })?;
    let token = credential
        .get_token(&[FOUNDRY_TOKEN_SCOPE], None)
        .await
        .map_err(|e| {
            InvokerError::Execute(format!("Failed to acquire Entra ID token: {e}").into())
        })?;
    Ok(("Authorization", format!("Bearer {}", token.token.secret())))
}

/// Stub when the `entra_id` feature is not enabled.
#[cfg(not(feature = "entra_id"))]
async fn get_entra_token() -> Result<(&'static str, String), InvokerError> {
    Err(InvokerError::Execute(
        "Foundry connection requires Entra ID auth. Enable the 'entra_id' feature on prompty-foundry, \
         or provide an API key in model.connection.apiKey"
            .to_string()
            .into(),
    ))
}

// ---------------------------------------------------------------------------
// SSE stream parser — same OpenAI SSE format, copied for crate boundaries
// ---------------------------------------------------------------------------

use std::collections::VecDeque;
use std::pin::Pin;
use std::task::{Context, Poll};

use bytes::Bytes;
use futures::Stream;

/// SSE parser for Azure OpenAI (same format as OpenAI).
struct FoundrySseParser {
    inner: Pin<Box<dyn Stream<Item = Result<Bytes, reqwest::Error>> + Send>>,
    buffer: String,
    pending: VecDeque<Value>,
    done: bool,
}

impl FoundrySseParser {
    fn new(inner: impl Stream<Item = Result<Bytes, reqwest::Error>> + Send + 'static) -> Self {
        Self {
            inner: Box::pin(inner),
            buffer: String::new(),
            pending: VecDeque::new(),
            done: false,
        }
    }

    fn parse_buffer(&mut self) {
        while let Some(pos) = self.buffer.find("\n\n") {
            let event = self.buffer[..pos].to_string();
            self.buffer = self.buffer[pos + 2..].to_string();

            for line in event.lines() {
                if let Some(data) = line
                    .strip_prefix("data: ")
                    .or_else(|| line.strip_prefix("data:"))
                {
                    let data = data.trim();
                    if data == "[DONE]" {
                        self.done = true;
                        return;
                    }
                    match serde_json::from_str::<Value>(data) {
                        Ok(parsed) => self.pending.push_back(parsed),
                        Err(e) => {
                            self.pending.push_back(serde_json::json!({
                                "error": {
                                    "type": "sse_parse_error",
                                    "message": format!("Failed to parse SSE data: {e}"),
                                    "raw": data,
                                }
                            }));
                        }
                    }
                }
            }
        }
    }
}

impl Stream for FoundrySseParser {
    type Item = Value;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        loop {
            if let Some(item) = self.pending.pop_front() {
                return Poll::Ready(Some(item));
            }
            if self.done {
                return Poll::Ready(None);
            }

            match self.inner.as_mut().poll_next(cx) {
                Poll::Ready(Some(Ok(bytes))) => {
                    match std::str::from_utf8(&bytes) {
                        Ok(text) => self.buffer.push_str(text),
                        Err(e) => {
                            self.pending.push_back(serde_json::json!({
                                "error": {
                                    "type": "sse_decode_error",
                                    "message": format!("Invalid UTF-8 in SSE stream: {e}"),
                                }
                            }));
                        }
                    }
                    self.parse_buffer();
                }
                Poll::Ready(Some(Err(e))) => {
                    self.pending.push_back(serde_json::json!({
                        "error": {
                            "type": "sse_transport_error",
                            "message": format!("SSE stream error: {e}"),
                        }
                    }));
                    self.done = true;
                    if let Some(item) = self.pending.pop_front() {
                        return Poll::Ready(Some(item));
                    }
                    return Poll::Ready(None);
                }
                Poll::Ready(None) => {
                    self.done = true;
                    return Poll::Ready(None);
                }
                Poll::Pending => {
                    return Poll::Pending;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use prompty::model::context::LoadContext;
    use serde_json::json;
    use serial_test::serial;

    fn make_agent(model_json: Value) -> Agent {
        let mut data = json!({
            "name": "test",
            "kind": "prompt",
            "model": model_json,
        });
        data["instructions"] = json!("test");
        Agent::load_from_value(&data, &LoadContext::default())
    }

    #[tokio::test]
    #[serial]
    async fn test_build_url_api_key_connection() {
        let agent = make_agent(json!({
            "id": "gpt-4",
            "connection": {
                "kind": "key",
                "endpoint": "https://myresource.openai.azure.com",
                "apiKey": "test-key"
            }
        }));
        let (url, _) = build_azure_request(&agent, "chat").await.unwrap();
        assert!(url.starts_with(
            "https://myresource.openai.azure.com/openai/deployments/gpt-4/chat/completions"
        ));
        assert!(url.contains("api-version="));
    }

    #[tokio::test]
    #[serial]
    async fn test_build_url_foundry_connection() {
        // Foundry connections typically use Entra ID, but for testing we
        // supply a Foundry inference credential via env var since Entra ID may not be enabled
        // SAFETY: tests run single-threaded (--test-threads=1) so env var mutation is safe
        unsafe { std::env::set_var("AZURE_INFERENCE_CREDENTIAL", "test-foundry-key") };
        let agent = make_agent(json!({
            "id": "gpt-4o",
            "connection": {
                "kind": "foundry",
                "endpoint": "https://myresource.services.ai.azure.com/api/projects/my-project",
                "name": "my-conn"
            }
        }));
        let (url, _) = build_azure_request(&agent, "chat").await.unwrap();
        // Foundry endpoint should convert the project endpoint to the OpenAI/v1 endpoint
        assert!(url.starts_with("https://myresource.openai.azure.com/openai/v1/chat/completions"));
        unsafe { std::env::remove_var("AZURE_INFERENCE_CREDENTIAL") };
    }

    #[tokio::test]
    #[serial]
    async fn test_build_url_embedding() {
        let agent = make_agent(json!({
            "id": "text-embedding-3-small",
            "connection": {
                "kind": "key",
                "endpoint": "https://myresource.openai.azure.com",
                "apiKey": "test-key"
            }
        }));
        let (url, _) = build_azure_request(&agent, "embedding").await.unwrap();
        assert!(url.contains("/embeddings?"));
    }

    #[tokio::test]
    #[serial]
    async fn test_build_url_image() {
        let agent = make_agent(json!({
            "id": "dall-e-3",
            "connection": {
                "kind": "key",
                "endpoint": "https://myresource.openai.azure.com",
                "apiKey": "test-key"
            }
        }));
        let (url, _) = build_azure_request(&agent, "image").await.unwrap();
        assert!(url.contains("/images/generations?"));
    }

    #[tokio::test]
    #[serial]
    async fn test_auth_header_api_key() {
        let agent = make_agent(json!({
            "id": "gpt-4",
            "connection": {
                "kind": "key",
                "endpoint": "https://myresource.openai.azure.com",
                "apiKey": "my-azure-key"
            }
        }));
        let (name, value) = get_auth_header(&agent).await.unwrap();
        assert_eq!(name, "api-key");
        assert_eq!(value, "my-azure-key");
    }

    #[tokio::test]
    #[serial]
    async fn test_auth_header_foundry_bearer_token() {
        let agent = make_agent(json!({
            "id": "gpt-4o",
            "connection": {
                "kind": "foundry",
                "endpoint": "https://resource.services.ai.azure.com/api/projects/project",
                "bearerToken": "caller-token"
            }
        }));
        let (name, value) = get_auth_header(&agent).await.unwrap();
        assert_eq!(name, "Authorization");
        assert_eq!(value, ["Bearer", "caller-token"].join(" "));
    }

    #[test]
    #[serial]
    fn test_strip_project_path() {
        assert_eq!(
            strip_project_path("https://myresource.services.ai.azure.com/api/projects/my-project"),
            "https://myresource.openai.azure.com/openai/v1"
        );
        assert_eq!(
            strip_project_path("https://myresource.openai.azure.com"),
            "https://myresource.openai.azure.com/openai/v1"
        );
        assert_eq!(
            strip_project_path("https://myresource.openai.azure.com/openai/v1"),
            "https://myresource.openai.azure.com/openai/v1"
        );
    }

    #[test]
    #[serial]
    fn test_deployment_from_model_id() {
        let agent = make_agent(json!({
            "id": "my-deployment-name",
            "connection": {
                "kind": "key",
                "endpoint": "https://myresource.openai.azure.com",
                "apiKey": "key"
            }
        }));
        let deployment = get_deployment(&agent, "chat").unwrap();
        assert_eq!(deployment, "my-deployment-name");
    }

    #[tokio::test]
    #[serial]
    async fn test_missing_deployment_is_model_id_required_without_env_fallback() {
        let agent = make_agent(json!({
            "provider": "foundry",
            "apiType": "embedding",
            "connection": {
                "kind": "key",
                "endpoint": "https://myresource.openai.azure.com",
                "apiKey": "key"
            }
        }));
        let error = FoundryExecutor
            .execute(&agent, &[])
            .await
            .expect_err("missing model.id must fail");
        let InvokerError::ModelIdRequired(error) = error else {
            panic!("expected ModelIdRequired, got {error:?}");
        };
        assert_eq!(error.provider, "foundry");
        assert_eq!(error.api_type, "embedding");
    }

    #[test]
    #[serial]
    fn test_api_version_default() {
        let agent = make_agent(json!({
            "id": "gpt-4",
            "connection": {
                "kind": "key",
                "endpoint": "https://myresource.openai.azure.com",
                "apiKey": "key"
            }
        }));
        let version = get_api_version(&agent);
        assert_eq!(version, DEFAULT_API_VERSION);
    }

    #[tokio::test]
    #[serial]
    async fn test_unsupported_api_type() {
        let agent = make_agent(json!({
            "id": "gpt-4",
            "connection": {
                "kind": "key",
                "endpoint": "https://myresource.openai.azure.com",
                "apiKey": "key"
            }
        }));
        let result = build_azure_request(&agent, "unknown").await;
        assert!(result.is_err());
    }

    // --- Responses API ---

    /// Captured HTTP request seen by the mock server.
    struct CapturedRequest {
        request_line: String,
        headers: String,
        body: Value,
    }

    /// Serve a single HTTP request, replying with `content_type` + `body`.
    async fn serve_once(
        content_type: &'static str,
        body: String,
    ) -> (String, tokio::task::JoinHandle<CapturedRequest>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut raw = Vec::new();
            let mut buffer = [0u8; 4096];
            let (head, body_start) = loop {
                let n = socket.read(&mut buffer).await.unwrap();
                assert!(n > 0, "connection closed before request headers");
                raw.extend_from_slice(&buffer[..n]);
                if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                    break (String::from_utf8_lossy(&raw[..pos]).to_string(), pos + 4);
                }
            };
            let content_length = head
                .lines()
                .find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.eq_ignore_ascii_case("content-length")
                        .then(|| value.trim().parse::<usize>().unwrap())
                })
                .unwrap_or(0);
            while raw.len() < body_start + content_length {
                let n = socket.read(&mut buffer).await.unwrap();
                assert!(n > 0, "connection closed before request body");
                raw.extend_from_slice(&buffer[..n]);
            }
            let response = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: {content_type}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
            socket.write_all(response.as_bytes()).await.unwrap();
            socket.shutdown().await.unwrap();

            let (request_line, headers) = head.split_once("\r\n").unwrap_or((&head, ""));
            CapturedRequest {
                request_line: request_line.to_string(),
                headers: headers.to_ascii_lowercase(),
                body: serde_json::from_slice(&raw[body_start..body_start + content_length])
                    .unwrap(),
            }
        });
        (format!("http://{address}"), server)
    }

    fn responses_agent(endpoint: &str) -> Agent {
        make_agent(json!({
            "id": "my-gpt-deployment",
            "provider": "foundry",
            "apiType": "responses",
            "connection": { "kind": "key", "endpoint": endpoint, "apiKey": "azure-key" },
            "options": { "temperature": 0.2 }
        }))
    }

    #[tokio::test]
    #[serial]
    async fn test_build_url_responses_api_key_uses_openai_v1_surface() {
        let agent = responses_agent("https://myresource.openai.azure.com/");
        let (url, (header, value)) = build_azure_request(&agent, "responses").await.unwrap();
        assert_eq!(
            url,
            "https://myresource.openai.azure.com/openai/v1/responses"
        );
        assert_eq!((header, value.as_str()), ("api-key", "azure-key"));

        let agent = responses_agent("https://myresource.openai.azure.com/openai/v1");
        let (url, _) = build_azure_request(&agent, "responses").await.unwrap();
        assert_eq!(
            url,
            "https://myresource.openai.azure.com/openai/v1/responses"
        );
    }

    #[tokio::test]
    #[serial]
    async fn test_build_url_responses_foundry_connection() {
        let agent = make_agent(json!({
            "id": "gpt-4o",
            "apiType": "responses",
            "connection": {
                "kind": "foundry",
                "endpoint": "https://myresource.services.ai.azure.com/api/projects/my-project",
                "bearerToken": "caller-token"
            }
        }));
        let (url, (header, value)) = build_azure_request(&agent, "responses").await.unwrap();
        assert_eq!(
            url,
            "https://myresource.openai.azure.com/openai/v1/responses"
        );
        assert_eq!(header, "Authorization");
        assert_eq!(value, ["Bearer", "caller-token"].join(" "));
    }

    #[tokio::test]
    #[serial]
    async fn test_execute_responses_posts_to_v1_with_deployment_as_model() {
        use prompty::interfaces::Processor;

        let response = json!({
            "object": "response",
            "id": "resp_1",
            "status": "completed",
            "output": [{
                "type": "message",
                "role": "assistant",
                "content": [{ "type": "output_text", "text": "Hello from Foundry Responses" }]
            }]
        });
        let (endpoint, server) = serve_once("application/json", response.to_string()).await;
        let agent = responses_agent(&endpoint);
        let messages = [
            Message::with_text(prompty::Role::System, "Be brief."),
            Message::with_text(prompty::Role::User, "hi"),
        ];

        let raw = FoundryExecutor.execute(&agent, &messages).await.unwrap();
        let request = server.await.unwrap();

        assert_eq!(request.request_line, "POST /openai/v1/responses HTTP/1.1");
        assert!(request.headers.contains("api-key: azure-key"));
        assert_eq!(request.body["model"], "my-gpt-deployment");
        assert!(request.body["input"].is_array());
        assert!(request.body.get("messages").is_none());
        assert!(request.body.get("stream").is_none());

        let result = crate::FoundryProcessor.process(&agent, raw).await.unwrap();
        assert_eq!(result, "Hello from Foundry Responses");
    }

    #[tokio::test]
    #[serial]
    async fn test_execute_stream_responses() {
        use futures::StreamExt;
        use prompty::interfaces::Processor;

        let events = [
            json!({"type": "response.created", "response": {"id": "resp_1", "status": "in_progress"}}),
            json!({"type": "response.output_text.delta", "item_id": "msg_1", "output_index": 0, "content_index": 0, "delta": "Hello"}),
            json!({"type": "response.output_text.delta", "item_id": "msg_1", "output_index": 0, "content_index": 0, "delta": " stream"}),
            json!({"type": "response.completed", "response": {"id": "resp_1", "status": "completed"}}),
        ];
        let sse: String = events
            .iter()
            .map(|event| {
                format!(
                    "event: {}\ndata: {event}\n\n",
                    event["type"].as_str().unwrap()
                )
            })
            .collect();
        let (endpoint, server) = serve_once("text/event-stream", sse).await;
        let agent = responses_agent(&endpoint);
        let messages = [Message::with_text(prompty::Role::User, "hi")];

        let stream = FoundryExecutor
            .execute_stream(&agent, &messages)
            .await
            .unwrap();
        let mut processed = crate::FoundryProcessor.process_stream(stream).unwrap();
        let mut text = String::new();
        while let Some(chunk) = processed.next().await {
            if let prompty::types::StreamChunk::Text(value) = chunk {
                text.push_str(&value);
            }
        }
        let request = server.await.unwrap();

        assert_eq!(text, "Hello stream");
        assert_eq!(request.request_line, "POST /openai/v1/responses HTTP/1.1");
        assert_eq!(request.body["model"], "my-gpt-deployment");
        assert_eq!(request.body["stream"], true);
        assert!(request.body.get("stream_options").is_none());
    }

    #[test]
    fn test_responses_tool_messages_preserve_function_call_items() {
        let calls = vec![prompty::types::ToolCall {
            id: "call_1".to_string(),
            name: "lookup".to_string(),
            arguments: "{}".to_string(),
        }];
        let item = json!({
            "type": "function_call",
            "id": "fc_1",
            "call_id": "call_1",
            "name": "lookup",
            "arguments": "{}",
            "status": "completed"
        });

        let messages = FoundryExecutor.format_tool_messages(
            &json!({ "object": "response", "output": [item.clone()] }),
            &calls,
            &["result".to_string()],
            None,
        );
        assert_eq!(
            messages[0].metadata["responses_function_call"]["id"],
            "fc_1"
        );
        assert!(messages[0].metadata.get("tool_calls").is_none());

        let messages = FoundryExecutor.format_stream_tool_messages(
            &[json!({ "type": "response.output_item.done", "output_index": 0, "item": item })],
            &calls,
            &["result".to_string()],
            None,
        );
        assert_eq!(
            messages[0].metadata["responses_function_call"]["id"],
            "fc_1"
        );
        assert!(messages[0].metadata.get("tool_calls").is_none());
    }
    // --- Reference connection resolution tests ---

    #[test]
    #[serial]
    fn test_resolve_connection_passthrough() {
        let agent = make_agent(json!({
            "id": "gpt-4",
            "connection": {
                "kind": "key",
                "endpoint": "https://myresource.openai.azure.com",
                "apiKey": "test-key"
            }
        }));
        let conn = resolve_connection(&agent).unwrap();
        assert_eq!(conn.get("kind").unwrap().as_str().unwrap(), "key");
        assert_eq!(conn.get("apiKey").unwrap().as_str().unwrap(), "test-key");
    }

    #[test]
    #[serial]
    fn test_resolve_connection_reference_missing_name() {
        let agent = make_agent(json!({
            "id": "gpt-4",
            "connection": { "kind": "reference" }
        }));
        let result = resolve_connection(&agent);
        assert!(result.is_err());
        assert!(result.unwrap_err().to_string().contains("name"));
    }

    #[test]
    #[serial]
    fn test_resolve_connection_reference_success() {
        prompty::connections::clear_connections();
        prompty::connections::register_connection(
            "azure-prod",
            json!({
                "kind": "key",
                "endpoint": "https://prod.openai.azure.com",
                "apiKey": "prod-key"
            }),
        );

        let agent = make_agent(json!({
            "id": "gpt-4",
            "connection": { "kind": "reference", "name": "azure-prod" }
        }));

        let conn = resolve_connection(&agent).unwrap();
        assert_eq!(
            conn.get("endpoint").unwrap().as_str().unwrap(),
            "https://prod.openai.azure.com"
        );
        assert_eq!(conn.get("apiKey").unwrap().as_str().unwrap(), "prod-key");

        prompty::connections::clear_connections();
    }

    #[tokio::test]
    #[serial]
    async fn test_reference_connection_flows_to_auth_header() {
        prompty::connections::clear_connections();
        prompty::connections::register_connection(
            "azure-resolved",
            json!({
                "kind": "key",
                "endpoint": "https://resolved.openai.azure.com",
                "apiKey": "resolved-key"
            }),
        );

        let agent = make_agent(json!({
            "id": "gpt-4",
            "connection": { "kind": "reference", "name": "azure-resolved" }
        }));

        let (header_name, header_value) = get_auth_header(&agent).await.unwrap();
        assert_eq!(header_name, "api-key");
        assert_eq!(header_value, "resolved-key");

        prompty::connections::clear_connections();
    }

    // --- Entra ID stub test ---

    #[tokio::test]
    #[serial]
    #[cfg(not(feature = "entra_id"))]
    async fn test_auth_header_foundry_no_key_no_entra() {
        prompty::connections::clear_connections();
        // Remove env var to ensure no fallback
        // SAFETY: tests run single-threaded
        unsafe { std::env::remove_var("AZURE_OPENAI_API_KEY") };

        let agent = make_agent(json!({
            "id": "gpt-4",
            "connection": {
                "kind": "foundry",
                "endpoint": "https://resource.services.ai.azure.com/api/projects/proj"
            }
        }));
        let result = get_auth_header(&agent).await;
        // Without entra_id feature: should error (can't get token).
        assert!(result.is_err());
    }
}
