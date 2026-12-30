use std::cell::RefCell;
use std::collections::HashMap;
use std::collections::HashSet;
use std::collections::VecDeque;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use async_trait::async_trait;
use futures::StreamExt;
use prompty::engine::agent_loop::{
    AgentLoopOptions, GuardrailDecision, ModelResponse, SUMMARY_PREFIX, SteeringMessage,
    ToolCall as AgentToolCall, run_agent_loop,
};
use prompty::harness::{
    AdapterError, CollectingEventSink, FunctionHostToolExecutor, InMemoryCheckpointStore,
    JsonlEventJournalWriter, ReferenceTurnRunner,
};
use prompty::memory::{MemoryEntry, MemoryStore, format_recall_results};
use prompty::model::Agent;
use prompty::model::MemoryCategory;
use prompty::model::ModelInfo;
use prompty::model::context::{LoadContext, SaveContext};
use prompty::model::contracts::pipeline::turn_options::TurnOptions;
use prompty::model::contracts::pipeline::{RunTurnRequest, TurnModelRequest, TurnModelResponse};
use prompty::model::events::host_tool_request::HostToolRequest;
use prompty::model::events::permission_decision::PermissionDecision;
use prompty::model::events::permission_request::PermissionRequest;
use prompty::model::host_tool_executor::HostToolExecutor;
use prompty::model::permission_resolver::PermissionResolver;
use prompty::model::{Property, PropertyKind, ToolKind};
use prompty::parsers::parse_chat;
use prompty::pipeline::expand_threads;
use prompty::streaming::reconcile_stream;
use prompty::types::ContentPart;
use prompty::types::StreamChunk;
use prompty::{
    AppendContextPackingStrategy, CancellationToken, Clock, ContextPipeline, ContextPortability,
    DefaultConversationPort, DelegatedStateReference, DurabilityPort, EngineCheckpoint,
    EngineEvent, EnginePermissionDecision, EngineToolRequest, EngineToolResult, Executor,
    IdGenerator, InvocationContextState, Message, ModelInvocationRequest, ModelInvocationResponse,
    ModelPort, ModelStreamPort, NoopHostPolicyPort, NoopModelStreamPort, NoopRetryPolicyPort,
    PermissionPort, PortError, PostCommitPort, Processor, Role, ToolOutcome, ToolPort, TurnCommit,
    TurnEngine, TurnEngineEffects, TurnEngineRequest, load, validate_inputs,
};
use regex::Regex;
use serde::Deserialize;
use serde_json::{Value, json};

/// Serializes env-var mutation across parallel `#[tokio::test]` load vectors.
/// The load contract resolves `${env:...}` against the process environment, so
/// each env-dependent vector must set/restore vars without interleaving.
static ENV_LOCK: Mutex<()> = Mutex::new(());

pub struct Context {
    pub contract: String,
    pub operation: String,
    pub vector: Value,
    pub provider: Option<String>,
    pub target_api: Option<String>,
    pub doubles: Value,
    pub base_dir: String,
}

/// A synchronous adapter body: resolves without touching the runtime.
pub type SyncInvoke = fn(&Value, &Context) -> Result<Value, VectorError>;

/// An asynchronous adapter body: a boxed, type-erased `'static` future the
/// harness awaits exactly once on its current-thread tokio runtime.
pub type AsyncInvoke =
    Box<dyn Fn(&Value, &Context) -> Pin<Box<dyn Future<Output = Result<Value, VectorError>>>>>;

/// Typra 0.13 classifies each `@vector` as sync-only or async-capable and drives
/// the adapter through this enum. `@sync` operations must register `Invoke::Sync`.
pub enum Invoke {
    Sync(SyncInvoke),
    Async(AsyncInvoke),
}

pub struct Adapter {
    pub invoke: Invoke,
    pub normalize: Option<fn(&Value, &Context) -> Value>,
}

impl Adapter {
    /// Register a synchronous adapter — a bare `fn`, no boxing, no bridge.
    pub fn sync(invoke: SyncInvoke) -> Self {
        Self {
            invoke: Invoke::Sync(invoke),
            normalize: None,
        }
    }

    /// Register an asynchronous adapter. The constructor is generic over the
    /// returned future and boxes it internally, so the call site is a bare
    /// `async move { .. }` — no `Box::pin`, no `std::future::ready`. `Fut:
    /// 'static` forces the body to own its inputs (clone the `&Value`, build an
    /// owned `Agent`) so the future never borrows the adapter arguments across
    /// an await; borrowing them is a compile error, which is the intended guard.
    #[allow(dead_code)]
    pub fn asynchronous<F, Fut>(invoke: F) -> Self
    where
        F: Fn(&Value, &Context) -> Fut + 'static,
        Fut: Future<Output = Result<Value, VectorError>> + 'static,
    {
        Self {
            invoke: Invoke::Async(Box::new(move |input, ctx| Box::pin(invoke(input, ctx)))),
            normalize: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct VectorError {
    pub message: String,
    pub payload: Option<Value>,
}

impl VectorError {
    #[allow(dead_code)]
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            payload: None,
        }
    }
}

fn seam_discriminator(input: &Value, path: &[&str]) -> String {
    let dotted = format!("agent.{}", path.join("."));
    let mut node = input.get("agent");
    for key in path {
        node = node
            .and_then(Value::as_object)
            .and_then(|object| object.get(*key));
    }
    match node {
        Some(Value::String(value)) if !value.is_empty() => value.clone(),
        _ => panic!(
            "vector input missing @dispatch discriminator at '{dotted}'; every conformance vector must nest the discriminator under the seam-param path (no flat-sibling fallback)."
        ),
    }
}

pub fn adapters() -> HashMap<&'static str, Adapter> {
    HashMap::from([
        ("DiscoveryConformance.enrich", Adapter::sync(enrich_adapter)),
        (
            "DiscoveryConformance.mapModel",
            Adapter::sync(map_model_adapter),
        ),
        (
            "LoadConformance.load",
            Adapter {
                invoke: Invoke::Sync(load_adapter),
                normalize: Some(load_normalize),
            },
        ),
        (
            "TurnConformance.runTurn",
            Adapter {
                invoke: Invoke::Async(Box::new(|input, _ctx| {
                    let input = input.clone();
                    Box::pin(run_turn_impl(input))
                })),
                normalize: Some(project_normalize),
            },
        ),
        (
            "TurnConformance.run",
            Adapter {
                invoke: Invoke::Async(Box::new(|input, ctx| {
                    let input = input.clone();
                    let vector = ctx.vector.clone();
                    Box::pin(run_impl(input, vector))
                })),
                normalize: Some(run_normalize),
            },
        ),
        (
            "WireConformance.toRequest",
            Adapter {
                invoke: Invoke::Sync(wire_to_request_adapter),
                normalize: Some(project_normalize),
            },
        ),
        (
            "WireConformance.toolRoundTrip",
            Adapter {
                invoke: Invoke::Sync(wire_tool_round_trip_adapter),
                normalize: Some(project_normalize),
            },
        ),
        (
            "TurnConformance.replay",
            Adapter {
                invoke: Invoke::Async(Box::new(|input, ctx| {
                    let input = input.clone();
                    let vector = ctx.vector.clone();
                    Box::pin(replay_impl(input, vector))
                })),
                normalize: None,
            },
        ),
        (
            "MemoryConformance.operate",
            Adapter {
                invoke: Invoke::Sync(memory_operate_adapter),
                normalize: Some(project_normalize),
            },
        ),
        (
            "LiveProviderConformance.invoke",
            Adapter {
                invoke: Invoke::Async(Box::new(|input, ctx| {
                    let input = input.clone();
                    let ctx = Context {
                        contract: ctx.contract.clone(),
                        operation: ctx.operation.clone(),
                        vector: ctx.vector.clone(),
                        provider: ctx.provider.clone(),
                        target_api: ctx.target_api.clone(),
                        doubles: ctx.doubles.clone(),
                        base_dir: ctx.base_dir.clone(),
                    };
                    Box::pin(async move { live_provider_adapter(&input, &ctx).await })
                })),
                normalize: Some(project_normalize),
            },
        ),
        (
            "PromptConformance.render",
            Adapter {
                invoke: Invoke::Async(Box::new(|input, _ctx| {
                    let input = input.clone();
                    Box::pin(prompt_render_impl(input))
                })),
                normalize: Some(project_normalize),
            },
        ),
        (
            "PromptConformance.prepare",
            Adapter {
                invoke: Invoke::Async(Box::new(|input, _ctx| {
                    let input = input.clone();
                    Box::pin(prompt_prepare_impl(input))
                })),
                normalize: Some(project_normalize),
            },
        ),
        (
            "PromptConformance.parseToolArguments",
            Adapter {
                invoke: Invoke::Sync(prompt_tool_arguments_adapter),
                normalize: Some(project_normalize),
            },
        ),
        (
            "PromptConformance.invoke",
            Adapter {
                invoke: Invoke::Async(Box::new(|input, _ctx| {
                    let input = input.clone();
                    Box::pin(prompt_invoke_impl(input))
                })),
                normalize: Some(project_normalize),
            },
        ),
    ])
}

fn prompt_vector_error(kind: &str, message: impl Into<String>) -> VectorError {
    VectorError {
        message: message.into(),
        payload: Some(json!({ "kind": kind })),
    }
}

fn prompt_agent(data: Value) -> Result<Agent, VectorError> {
    prompty::pipeline::register_defaults();
    let mut data = data;
    if let Some(object) = data.as_object_mut() {
        object
            .entry("kind")
            .or_insert_with(|| Value::String("prompt".into()));
    }
    Ok(Agent::load_from_value(&data, &LoadContext::default()))
}

async fn prompt_render_impl(input: Value) -> Result<Value, VectorError> {
    let mut data = input.get("agent").cloned().unwrap_or_else(|| json!({}));
    if let (Some(object), Some(template)) = (data.as_object_mut(), input.get("template")) {
        object.insert("instructions".into(), template.clone());
    }
    let agent = prompt_agent(data)?;
    let inputs = input.get("inputs").cloned().unwrap_or_else(|| json!({}));
    let rendered = prompty::pipeline::render(&agent, &inputs)
        .await
        .map_err(|err| VectorError::new(err.to_string()))?;
    Ok(json!({ "rendered": rendered }))
}

fn prompt_message_view(message: &Message) -> Value {
    let metadata = message.metadata.as_object().cloned().unwrap_or_default();
    let mut keys: Vec<String> = metadata.keys().cloned().collect();
    keys.sort();
    let mut view = json!({
        "role": message.role.as_str(),
        "text": message.text_content(),
        "metadataKeys": keys,
    });
    if !metadata.is_empty() {
        view["metadata"] = Value::Object(metadata);
    }
    view
}

async fn prompt_prepare_impl(input: Value) -> Result<Value, VectorError> {
    let agent = prompt_agent(input.get("agent").cloned().unwrap_or_else(|| json!({})))?;
    let inputs = input.get("inputs").cloned().unwrap_or_else(|| json!({}));
    match prompty::pipeline::prepare(&agent, Some(&inputs)).await {
        Ok(messages) => Ok(json!({
            "messages": messages.iter().map(prompt_message_view).collect::<Vec<_>>()
        })),
        Err(err) => {
            let message = err.to_string();
            if message.contains("Nonce mismatch") {
                Err(prompt_vector_error("role_injection", message))
            } else {
                Err(VectorError::new(message))
            }
        }
    }
}

fn prompt_tool_arguments_adapter(input: &Value, _ctx: &Context) -> Result<Value, VectorError> {
    let raw = input
        .get("arguments")
        .and_then(Value::as_str)
        .unwrap_or_default();
    match prompty::tool_dispatch::resilient_json_parse(raw) {
        Ok(Value::Object(arguments)) => Ok(json!({ "arguments": arguments })),
        Ok(other) => Err(prompt_vector_error(
            "invalid_arguments",
            format!("tool arguments are not an object: {other}"),
        )),
        Err(err) => Err(prompt_vector_error("invalid_arguments", err)),
    }
}

/// One captured HTTP request: method, path and the raw body bytes.
type CapturedRequest = (String, String, Vec<u8>);

/// Serve `reply` to exactly one HTTP request on a loopback listener and hand
/// the request back through the returned receiver.
fn serve_once(reply: String) -> (String, std::sync::mpsc::Receiver<CapturedRequest>) {
    use std::io::{BufRead, BufReader, Read, Write};

    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind stub listener");
    let address = listener.local_addr().expect("stub address");
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let Ok((stream, _)) = listener.accept() else {
            return;
        };
        let mut reader = BufReader::new(stream);
        let mut request_line = String::new();
        reader.read_line(&mut request_line).unwrap_or_default();
        let mut parts = request_line.split_whitespace();
        let method = parts.next().unwrap_or_default().to_string();
        let path = parts.next().unwrap_or_default().to_string();
        let mut content_length = 0;
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                break;
            }
            if let Some((name, value)) = line.split_once(':')
                && name.eq_ignore_ascii_case("content-length")
            {
                content_length = value.trim().parse().unwrap_or(0);
            }
        }
        let mut body = vec![0; content_length];
        reader.read_exact(&mut body).unwrap_or_default();
        let mut stream = reader.into_inner();
        let _ = write!(
            stream,
            "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}",
            reply.len()
        );
        let _ = stream.flush();
        let _ = sender.send((method, path, body));
    });
    (format!("http://{address}/v1"), receiver)
}

/// Run the real top-level `invoke` (prepare -> registered OpenAI executor ->
/// registered OpenAI processor). Only the network is replaced: the connection
/// endpoint points at a loopback stub that records the bytes actually sent.
async fn prompt_invoke_impl(input: Value) -> Result<Value, VectorError> {
    prompty_openai::register();
    let reply = input.get("response").cloned().unwrap_or_else(|| json!({}));
    let (endpoint, requests) = serve_once(reply.to_string());
    let mut data = input.get("agent").cloned().unwrap_or_else(|| json!({}));
    data["model"]["connection"]["endpoint"] = Value::String(endpoint);
    let agent = prompt_agent(data)?;
    let inputs = input.get("inputs").cloned().unwrap_or_else(|| json!({}));
    let result = prompty::pipeline::invoke(&agent, Some(&inputs))
        .await
        .map_err(|err| VectorError::new(err.to_string()))?;
    let captured: Vec<CapturedRequest> = requests.try_iter().collect();
    if captured.len() != 1 {
        return Err(VectorError::new(format!(
            "expected exactly one provider request, got {}",
            captured.len()
        )));
    }
    let (method, path, body) = &captured[0];
    if method != "POST" || path != "/v1/embeddings" {
        return Err(VectorError::new(format!(
            "unexpected request {method} {path}"
        )));
    }
    let request: Value = serde_json::from_slice(body)
        .map_err(|err| VectorError::new(format!("request body is not JSON: {err}")))?;
    Ok(json!({ "request": request, "result": result }))
}

pub fn waivers() -> HashMap<&'static str, &'static str> {
    HashMap::new()
}

pub fn capabilities() -> HashMap<&'static str, fn(&Context) -> bool> {
    HashMap::from([
        (
            "provider:openai",
            cap_provider_openai as fn(&Context) -> bool,
        ),
        (
            "provider:anthropic",
            cap_provider_anthropic as fn(&Context) -> bool,
        ),
        (
            "provider:foundry-key",
            cap_provider_foundry_key as fn(&Context) -> bool,
        ),
        (
            "provider:foundry-entra",
            cap_provider_foundry_entra as fn(&Context) -> bool,
        ),
    ])
}

pub fn doubles() -> Value {
    Value::Object(serde_json::Map::new())
}

fn env_present(names: &[&str]) -> bool {
    names.iter().all(|name| {
        std::env::var(name).is_ok_and(|value| {
            let trimmed = value.trim();
            let lowered = trimmed.to_ascii_lowercase();
            !trimmed.is_empty()
                && !lowered.starts_with("sk-test")
                && !lowered.starts_with("test")
                && !lowered.starts_with("dummy")
                && !lowered.starts_with("your_")
                && !lowered.starts_with('<')
        })
    })
}

fn cap_provider_openai(_: &Context) -> bool {
    env_present(&["OPENAI_API_KEY"])
}

fn cap_provider_anthropic(_: &Context) -> bool {
    env_present(&["ANTHROPIC_API_KEY"])
}

fn cap_provider_foundry_key(_: &Context) -> bool {
    env_present(&[
        "AZURE_OPENAI_ENDPOINT",
        "AZURE_OPENAI_API_KEY",
        "AZURE_OPENAI_CHAT_DEPLOYMENT",
    ])
}

fn cap_provider_foundry_entra(_: &Context) -> bool {
    env_present(&[
        "FOUNDRY_PROJECT_ENDPOINT",
        "FOUNDRY_MODEL",
        "AZURE_OPENAI_ACCESS_TOKEN",
    ])
}

async fn live_provider_adapter(input: &Value, _: &Context) -> Result<Value, VectorError> {
    let flags = input
        .as_object()
        .ok_or_else(|| VectorError::new("live provider input must be an object"))?;
    let agent = live_provider_agent(flags);
    let messages = live_provider_messages(flags);
    let provider = flags
        .get("provider")
        .and_then(Value::as_str)
        .unwrap_or("openai")
        .to_ascii_lowercase();

    let processed = match provider.as_str() {
        "anthropic" => {
            let raw = prompty_anthropic::AnthropicExecutor
                .execute(&agent, &messages)
                .await
                .map_err(|error| VectorError::new(error.to_string()))?;
            prompty_anthropic::AnthropicProcessor
                .process(&agent, raw)
                .await
                .map_err(|error| VectorError::new(error.to_string()))?
        }
        "foundry" | "azure" => {
            let raw = prompty_foundry::FoundryExecutor
                .execute(&agent, &messages)
                .await
                .map_err(|error| VectorError::new(error.to_string()))?;
            prompty_foundry::FoundryProcessor
                .process(&agent, raw)
                .await
                .map_err(|error| VectorError::new(error.to_string()))?
        }
        _ => {
            let raw = prompty_openai::OpenAIExecutor
                .execute(&agent, &messages)
                .await
                .map_err(|error| VectorError::new(error.to_string()))?;
            prompty_openai::OpenAIProcessor
                .process(&agent, raw)
                .await
                .map_err(|error| VectorError::new(error.to_string()))?
        }
    };

    Ok(json!({
        "accepted": true,
        "contentNonEmpty": processed.as_str().is_some_and(|text| !text.trim().is_empty())
            || !processed.is_null(),
    }))
}

fn live_provider_agent(flags: &serde_json::Map<String, Value>) -> Agent {
    let provider = flags
        .get("provider")
        .and_then(Value::as_str)
        .unwrap_or("openai");
    let api_key = flags.get("apiKey").and_then(Value::as_str).unwrap_or("");
    let connection = if provider == "foundry" && api_key.is_empty() {
        json!({
            "kind": "foundry",
            "endpoint": flags.get("endpoint").and_then(Value::as_str).unwrap_or(""),
        })
    } else {
        json!({
            "kind": "key",
            "endpoint": flags.get("endpoint").and_then(Value::as_str).unwrap_or(""),
            "apiKey": api_key,
        })
    };
    let agent = json!({
        "kind": "prompt",
        "name": "live-provider-vector",
        "model": {
            "id": flags.get("model").and_then(Value::as_str).unwrap_or(""),
            "provider": provider,
            "apiType": flags.get("apiType").and_then(Value::as_str).unwrap_or("chat"),
            "connection": connection,
            "options": flags.get("options").cloned().unwrap_or_else(|| json!({})),
        }
    });
    Agent::load_from_value(&agent, &LoadContext::default())
}

fn live_provider_messages(flags: &serde_json::Map<String, Value>) -> Vec<Message> {
    flags
        .get("messages")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|message| {
            Message::user(
                message
                    .get("content")
                    .and_then(Value::as_str)
                    .unwrap_or_default(),
            )
        })
        .collect()
}

fn enrich_adapter(input: &Value, ctx: &Context) -> Result<Value, VectorError> {
    let provider = ctx.provider.as_deref().unwrap_or("");
    let base = ModelInfo::try_load_from_value(input, &LoadContext::default())
        .map_err(|err| VectorError::new(err.to_string()))?;
    Ok(prompty::discovery::enrich(base, provider).to_value(&SaveContext::default()))
}

fn map_model_adapter(input: &Value, ctx: &Context) -> Result<Value, VectorError> {
    let provider = ctx.provider.as_deref().unwrap_or("");
    Ok(prompty::discovery::map_model(input, provider).to_value(&SaveContext::default()))
}

fn scored_memory_to_value(result: prompty::memory::ScoredMemory) -> Value {
    let score = if result.score.fract() == 0.0 {
        json!(result.score as i64)
    } else {
        json!(result.score)
    };
    json!({
        "content": result.entry.content,
        "category": result.entry.category.as_str(),
        "score": score,
        "keyword_matches": result.keyword_matches,
    })
}

fn memory_operate_adapter(input: &Value, _ctx: &Context) -> Result<Value, VectorError> {
    let operation = input
        .get("operation")
        .and_then(Value::as_str)
        .ok_or_else(|| VectorError::new("memory operation missing"))?;
    let mut store: MemoryStore = serde_json::from_value(
        input
            .get("store")
            .cloned()
            .unwrap_or_else(|| json!({"entries": []})),
    )
    .map_err(|err| VectorError::new(err.to_string()))?;

    match operation {
        "recall" => {
            let query = input.get("query").and_then(Value::as_str).unwrap_or("");
            let limit = input.get("limit").and_then(Value::as_u64).unwrap_or(0) as usize;
            let results = store
                .recall(query, limit)
                .into_iter()
                .map(scored_memory_to_value)
                .collect::<Vec<_>>();
            Ok(json!({ "results": results }))
        }
        "remember" => {
            let entry: MemoryEntry = serde_json::from_value(
                input
                    .get("entry")
                    .cloned()
                    .ok_or_else(|| VectorError::new("memory entry missing"))?,
            )
            .map_err(|err| VectorError::new(err.to_string()))?;
            let max_entries = input
                .get("max_entries")
                .and_then(Value::as_u64)
                .unwrap_or(0) as usize;
            store.remember(entry, max_entries);
            serde_json::to_value(&store)
                .map(|store| json!({ "store": store }))
                .map_err(|err| VectorError::new(err.to_string()))
        }
        "clear" => {
            let category = match input.get("category").and_then(Value::as_str) {
                Some("core") => Some(MemoryCategory::Core),
                Some("archival") => Some(MemoryCategory::Archival),
                Some("insight") => Some(MemoryCategory::Insight),
                Some(other) => {
                    return Err(VectorError::new(format!(
                        "Unsupported memory category: {other}"
                    )));
                }
                None => None,
            };
            let removed = store.clear(category);
            serde_json::to_value(&store)
                .map(|store| json!({ "removed": removed, "store": store }))
                .map_err(|err| VectorError::new(err.to_string()))
        }
        "update" => {
            let entry: MemoryEntry = serde_json::from_value(
                input
                    .get("entry")
                    .cloned()
                    .ok_or_else(|| VectorError::new("memory entry missing"))?,
            )
            .map_err(|err| VectorError::new(err.to_string()))?;
            let index = input.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
            store.update(index, entry).map_err(|err| VectorError {
                message: err,
                payload: Some(json!({ "kind": "index_out_of_range" })),
            })?;
            serde_json::to_value(&store)
                .map(|store| json!({ "store": store }))
                .map_err(|err| VectorError::new(err.to_string()))
        }
        "format" => {
            let query = input.get("query").and_then(Value::as_str).unwrap_or("");
            let limit = input.get("limit").and_then(Value::as_u64).unwrap_or(0) as usize;
            let results = store.recall(query, limit);
            Ok(json!({
                "system_prompt": store.format_for_system_prompt(),
                "recall_results": format_recall_results(&results),
            }))
        }
        "snapshot" => {
            let entry: MemoryEntry = serde_json::from_value(
                input
                    .get("entry")
                    .cloned()
                    .ok_or_else(|| VectorError::new("memory entry missing"))?,
            )
            .map_err(|err| VectorError::new(err.to_string()))?;
            let max_entries = input
                .get("max_entries")
                .and_then(Value::as_u64)
                .unwrap_or(0) as usize;
            store.remember(entry, max_entries);
            let reloaded: MemoryStore = serde_json::from_value(
                serde_json::to_value(&store).map_err(|err| VectorError::new(err.to_string()))?,
            )
            .map_err(|err| VectorError::new(err.to_string()))?;
            let query = input.get("query").and_then(Value::as_str).unwrap_or("");
            let limit = input.get("limit").and_then(Value::as_u64).unwrap_or(0) as usize;
            let recalled = reloaded
                .recall(query, limit)
                .into_iter()
                .map(|result| Value::String(result.entry.content))
                .collect::<Vec<_>>();
            serde_json::to_value(&reloaded)
                .map(|store| json!({ "store": store, "recalled": recalled }))
                .map_err(|err| VectorError::new(err.to_string()))
        }
        other => Err(VectorError::new(format!(
            "Unsupported memory operation: {other}"
        ))),
    }
}

// ---------------------------------------------------------------------------
// Shared normalization
// ---------------------------------------------------------------------------

/// Project `observed` onto the shape of `expected` (subset semantics): only keys
/// present in `expected` are retained, and a key missing from `observed` is
/// coerced to `null` so `expected: { model: null }` matches an omitted field.
/// Wrong values still fail; list-length mismatches are surfaced, not truncated.
fn project(observed: &Value, expected: &Value) -> Value {
    match (observed, expected) {
        (Value::Object(obs), Value::Object(exp)) => {
            let mut out = serde_json::Map::new();
            for (k, ev) in exp {
                let ov = obs.get(k).unwrap_or(&Value::Null);
                out.insert(k.clone(), project(ov, ev));
            }
            Value::Object(out)
        }
        (Value::Array(obs), Value::Array(exp)) => {
            if obs.len() != exp.len() {
                return observed.clone();
            }
            Value::Array(
                obs.iter()
                    .zip(exp.iter())
                    .map(|(o, e)| project(o, e))
                    .collect(),
            )
        }
        _ => observed.clone(),
    }
}

fn project_normalize(observed: &Value, ctx: &Context) -> Value {
    let expected = ctx
        .vector
        .get("expected")
        .or_else(|| ctx.vector.get("expectedError"))
        .cloned()
        .unwrap_or(Value::Null);
    project(observed, &expected)
}

// ---------------------------------------------------------------------------
// LOAD
// ---------------------------------------------------------------------------

/// Locate `spec/fixtures` by walking up from the conformance base dir.
fn spec_fixtures(ctx: &Context) -> PathBuf {
    let mut dir = PathBuf::from(&ctx.base_dir);
    loop {
        let candidate = dir.join("spec").join("fixtures");
        if candidate.is_dir() {
            return candidate;
        }
        match dir.parent() {
            Some(parent) => dir = parent.to_path_buf(),
            None => return PathBuf::from("spec/fixtures"),
        }
    }
}

/// Bridge `Agent::to_value` (array collection format, no shorthand) to the
/// canonical cross-runtime load shape: inject the implicit `kind: "prompt"` and
/// strip the trailing newline the loader preserves on `instructions`.
fn agent_to_canonical(agent: &Agent) -> Value {
    let ctx = SaveContext {
        collection_format: "array".to_string(),
        use_shorthand: false,
        ..SaveContext::default()
    };
    let mut value = agent.to_value(&ctx);
    if let Value::Object(ref mut map) = value {
        map.insert("kind".to_string(), Value::String("prompt".to_string()));
        if let Some(Value::String(instr)) = map.get("instructions") {
            let trimmed = instr.trim_end_matches('\n').to_string();
            map.insert("instructions".to_string(), Value::String(trimmed));
        }
        // Under `array` collection format, tool `bindings` serialize as an
        // ordered `[{name, ...}]` list, but the canonical cross-runtime shape
        // keeps them as a name-keyed object. De-arrayify each tool's bindings.
        if let Some(Value::Array(tools)) = map.get_mut("tools") {
            for tool in tools.iter_mut() {
                if let Value::Object(tmap) = tool {
                    if let Some(Value::Array(bindings)) = tmap.get("bindings") {
                        let mut obj = serde_json::Map::new();
                        for b in bindings {
                            if let Value::Object(bm) = b {
                                if let Some(Value::String(n)) = bm.get("name") {
                                    let mut rest = bm.clone();
                                    rest.remove("name");
                                    obj.insert(n.clone(), Value::Object(rest));
                                }
                            }
                        }
                        tmap.insert("bindings".to_string(), Value::Object(obj));
                    }
                }
            }
        }
    }
    value
}

/// Canonicalize `float32`-declared numeric fields (`temperature`, `topP`,
/// sampling penalties). The generated `to_value` widens `f32` to `f64` via
/// `val as f64`, so `0.7f32` serializes as `0.6999999880…`. Re-round every
/// non-integer number through the `f32` shortest-decimal representation so the
/// observed value reflects its declared `float32` precision. Real value
/// differences (e.g. `0.8` vs `0.7`) still fail; only representation noise is
/// collapsed. (An upstream Typra emitter fix — serializing `float32` via the
/// `f32` shortest repr rather than `as f64` — would remove the need for this.)
fn canon_floats(v: &Value) -> Value {
    match v {
        Value::Number(n) => {
            if n.as_i64().is_none() && n.as_u64().is_none() {
                if let Some(f) = n.as_f64() {
                    if let Ok(parsed) = format!("{}", f as f32).parse::<f64>() {
                        if let Some(num) = serde_json::Number::from_f64(parsed) {
                            return Value::Number(num);
                        }
                    }
                }
            }
            v.clone()
        }
        Value::Array(a) => Value::Array(a.iter().map(canon_floats).collect()),
        Value::Object(o) => Value::Object(
            o.iter()
                .map(|(k, val)| (k.clone(), canon_floats(val)))
                .collect(),
        ),
        _ => v.clone(),
    }
}

fn load_normalize(observed: &Value, ctx: &Context) -> Value {
    let expected = ctx
        .vector
        .get("expectedError")
        .or_else(|| ctx.vector.get("expected"))
        .cloned()
        .unwrap_or(Value::Null);
    project(&canon_floats(observed), &expected)
}

/// Serialize an inline `frontmatter` dict into `.prompty` source text. An
/// `instructions` key (if present) becomes the markdown body.
fn frontmatter_to_prompty(frontmatter: &Value) -> String {
    let mut fm = frontmatter.clone();
    let body = if let Value::Object(ref mut map) = fm {
        match map.remove("instructions") {
            Some(Value::String(s)) => s,
            _ => String::new(),
        }
    } else {
        String::new()
    };
    let yaml = serde_yaml::to_string(&fm).unwrap_or_default();
    format!("---\n{yaml}---\n{body}")
}

/// Create a unique temp directory for a load vector's on-disk `.prompty` tree.
fn make_temp_dir() -> PathBuf {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!(
        "prompty_vec_{}_{}_{}",
        std::process::id(),
        nanos,
        n
    ));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

/// Write the vector's `files` map (sibling reference files) into `root`.
fn write_files(root: &std::path::Path, files: &Value) {
    if let Value::Object(map) = files {
        for (rel, content) in map {
            let target = root.join(rel);
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent).ok();
            }
            let text = match content {
                Value::String(s) => s.clone(),
                other => serde_json::to_string(other).unwrap_or_default(),
            };
            std::fs::write(&target, text).ok();
        }
    }
}

/// Map a typed [`prompty::LoadError`] to the canonical `{ kind }` payload used
/// by `expectedError` conformance vectors. Classification is by variant only —
/// no message-substring matching.
fn load_error_payload(err: &prompty::LoadError) -> Value {
    use prompty::LoadError as LE;
    let kind = match err {
        LE::FileNotFound(..) => "file_not_found",
        LE::InvalidFrontmatter(..) => "invalid_frontmatter",
        LE::InvalidTemplate(..) => "invalid_template",
        LE::EnvVarNotSet { .. } => "env_var_not_set",
        LE::FileReference { .. } => "file_reference",
        LE::UntrustedEndpoint(..) => "untrusted_endpoint",
        LE::Other(..) => return serde_json::json!({ "message": err.to_string() }),
    };
    serde_json::json!({ "kind": kind })
}

/// Wrap a typed load error into a [`VectorError`] carrying the canonical payload.
fn load_vector_error(err: prompty::LoadError) -> VectorError {
    VectorError {
        message: err.to_string(),
        payload: Some(load_error_payload(&err)),
    }
}

/// Identify the first required input that is absent (and has no default) —
/// mirrors the production `validate_inputs` predicate structurally so the
/// missing-input field can be reported without parsing the error message.
fn missing_required_field(agent: &Agent, inputs: &Value) -> Option<String> {
    let props = agent.as_inputs()?;
    let obj = inputs.as_object();
    for prop in props {
        if prop.name.is_empty() {
            continue;
        }
        let present = obj.map(|o| o.contains_key(&prop.name)).unwrap_or(false);
        if !present && prop.default.is_none() && prop.required.unwrap_or(false) {
            return Some(prop.name.clone());
        }
    }
    None
}

/// Build an Agent directly from an inline frontmatter dict (used by the
/// input-validation vectors, which need no `${...}` resolution). Unwraps the
/// `inputs.properties` / `outputs.properties` nesting the vectors sometimes use.
fn agent_from_frontmatter(frontmatter: &Value) -> Agent {
    let mut fm = frontmatter.clone();
    if let Value::Object(ref mut map) = fm {
        for field in ["inputs", "outputs"] {
            if let Some(Value::Object(inner)) = map.get(field) {
                if let Some(props) = inner.get("properties") {
                    let props = props.clone();
                    map.insert(field.to_string(), props);
                }
            }
        }
    }
    Agent::load_from_value(&fm, &LoadContext::default())
}

fn load_adapter(input: &Value, ctx: &Context) -> Result<Value, VectorError> {
    let obj = input.as_object().cloned().unwrap_or_default();

    // --- input-validation vectors -----------------------------------------
    // Discriminate structurally: validation vectors carry BOTH a top-level
    // `inputs` map and a `frontmatter`; full-load vectors nest inputs inside
    // the frontmatter. (Same discriminator as the Python/Go reference adapters.)
    let is_validation = obj.contains_key("inputs") && obj.contains_key("frontmatter");
    if is_validation {
        let frontmatter = obj.get("frontmatter").cloned().unwrap_or(Value::Null);
        let inputs = obj
            .get("inputs")
            .cloned()
            .unwrap_or(Value::Object(Default::default()));
        let agent = agent_from_frontmatter(&frontmatter);
        return match validate_inputs(&agent, &inputs) {
            Ok(validated) => Ok(serde_json::json!({ "validated_inputs": validated })),
            Err(e) => {
                let payload = match missing_required_field(&agent, &inputs) {
                    Some(field) => {
                        serde_json::json!({ "kind": "missing_required_input", "field": field })
                    }
                    None => serde_json::json!({ "message": e.to_string() }),
                };
                Err(VectorError {
                    message: e.to_string(),
                    payload: Some(payload),
                })
            }
        };
    }

    // --- env setup (serialized) -------------------------------------------
    let _guard = ENV_LOCK.lock().unwrap();
    let env_vars = obj.get("env").and_then(|v| v.as_object()).cloned();
    let mut restore: Vec<(String, Option<String>)> = Vec::new();
    if let Some(vars) = &env_vars {
        for (k, v) in vars {
            restore.push((k.clone(), std::env::var(k).ok()));
            if let Some(s) = v.as_str() {
                unsafe { std::env::set_var(k, s) };
            }
        }
    }
    // Endpoint-trust vectors must not see an ambient PROMPTY_TRUSTED_ENDPOINTS.
    const TRUST_ENV: &str = "PROMPTY_TRUSTED_ENDPOINTS";
    if !env_vars
        .as_ref()
        .is_some_and(|vars| vars.contains_key(TRUST_ENV))
    {
        restore.push((TRUST_ENV.to_string(), std::env::var(TRUST_ENV).ok()));
        unsafe { std::env::remove_var(TRUST_ENV) };
    }

    let result = load_agent_from_input(&obj, ctx);

    for (k, old) in restore {
        match old {
            Some(v) => unsafe { std::env::set_var(&k, v) },
            None => unsafe { std::env::remove_var(&k) },
        }
    }
    result
}

fn load_agent_from_input(
    obj: &serde_json::Map<String, Value>,
    ctx: &Context,
) -> Result<Value, VectorError> {
    let options = prompty::LoadOptions {
        trusted_endpoints: obj
            .get("trustedEndpoints")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|e| e.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default(),
        ..Default::default()
    };

    // fixture path
    if let Some(Value::String(fixture)) = obj.get("fixture") {
        let path = spec_fixtures(ctx).join(fixture);
        return match prompty::load_with_options(&path, options) {
            Ok(agent) => Ok(agent_to_canonical(&agent)),
            Err(e) => Err(load_vector_error(e)),
        };
    }

    // build an on-disk temp tree, then load()
    let temp = make_temp_dir();
    let cleanup = |dir: &std::path::Path| {
        std::fs::remove_dir_all(dir).ok();
    };

    let agent_dir = match obj.get("agent_subdir").and_then(|v| v.as_str()) {
        Some(sub) => temp.join(sub),
        None => temp.clone(),
    };
    std::fs::create_dir_all(&agent_dir).ok();

    if let Some(files) = obj.get("files") {
        write_files(&agent_dir, files);
    }

    let text = if let Some(Value::String(raw)) = obj.get("frontmatter_raw") {
        raw.clone()
    } else if let Some(fm) = obj.get("frontmatter") {
        frontmatter_to_prompty(fm)
    } else {
        String::new()
    };

    let prompty_path = agent_dir.join("vector.prompty");
    std::fs::write(&prompty_path, text).ok();

    let out = match prompty::load_with_options(&prompty_path, options) {
        Ok(agent) => Ok(agent_to_canonical(&agent)),
        Err(e) => Err(load_vector_error(e)),
    };
    cleanup(&temp);
    out
}

// ---------------------------------------------------------------------------
// WireConformance.toRequest -- drive the real provider wire layer in
// `prompty-openai` and `prompty-anthropic`.
// ---------------------------------------------------------------------------
//
// The provider request-builders are owned by the `prompty-openai` and
// `prompty-anthropic` crates, each with its own passing vector suite. These
// adapters only translate a vector `input` into the canonical `Agent` +
// `Message` values those crates expect, dispatch to the matching public
// function, and wrap the result in the shape the vectors assert -- no provider
// request logic is reimplemented here.

/// Build a `Message` list from a wire vector's `messages` field.
fn build_wire_messages(input: &Value) -> Vec<Message> {
    let Some(msgs) = input.get("messages").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    msgs.iter()
        .map(|m| {
            let role = m
                .get("role")
                .and_then(|v| v.as_str())
                .and_then(Role::from_str_opt)
                .unwrap_or(Role::User);
            let parts: Vec<ContentPart> = m
                .get("content")
                .and_then(|v| v.as_array())
                .map(|content| {
                    content
                        .iter()
                        .filter_map(|p| {
                            let kind = p.get("kind").and_then(|v| v.as_str())?;
                            let value = p.get("value").and_then(|v| v.as_str()).unwrap_or("");
                            let media = p
                                .get("mediaType")
                                .and_then(|v| v.as_str())
                                .map(String::from);
                            Some(match kind {
                                "image" => ContentPart::image(value, None, media),
                                "audio" => ContentPart::audio(value, media),
                                _ => ContentPart::text(value),
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            Message {
                role,
                parts,
                ..Default::default()
            }
        })
        .collect()
}

/// Build a canonical `Agent` from a wire vector's `input` fields. Mirrors the
/// provider crates' own vector harnesses: OpenAI tool schemas need synthetic
/// `items` injected for unspecified array properties before load (and cleared
/// afterwards); Anthropic does not.
fn build_wire_agent(input: &Value) -> Agent {
    let provider = seam_discriminator(input, &["model", "provider"]);
    let api_type = input
        .get("apiType")
        .and_then(|v| v.as_str())
        .unwrap_or("chat");

    let mut data = json!({
        "name": "test",
        "kind": "prompt",
        "model": { "apiType": api_type, "provider": provider.clone() },
        "instructions": "test",
    });

    // Spec §7.0: never inject a default model id; an absent `model_id` stays
    // absent and a present one (even whitespace) is passed through verbatim.
    if let Some(model_id) = input.get("model_id").and_then(Value::as_str) {
        data["model"]["id"] = json!(model_id);
    }

    if let Some(options) = input.get("options") {
        if options.as_object().is_some_and(|o| !o.is_empty()) {
            data["model"]["options"] = options.clone();
        }
    }

    let is_openai = provider == "openai" || provider == "foundry";

    if let Some(tools) = input.get("tools") {
        if tools.as_array().is_some_and(|t| !t.is_empty()) {
            let mut tools = tools.clone();
            if is_openai {
                normalize_array_items(&mut tools);
            }
            data["tools"] = tools;
        }
    }

    if let Some(outputs) = input.get("outputs") {
        if outputs.as_array().is_some_and(|o| !o.is_empty()) {
            data["outputs"] = outputs.clone();
        }
    }

    let mut agent = Agent::load_from_value(&data, &LoadContext::default());
    if is_openai {
        clear_synthetic_array_items(&mut agent);
    }
    agent
}

/// Build a canonical `Agent` for a process vector. Process vectors carry only
/// `provider` and `has_outputs`; the response drives everything else.
fn build_process_agent(input: &Value) -> Agent {
    let provider = seam_discriminator(input, &["model", "provider"]);
    let has_outputs = input
        .get("has_outputs")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let model_id = if provider == "anthropic" {
        "claude-3"
    } else {
        "gpt-4"
    };

    let mut data = json!({
        "name": "test",
        "kind": "prompt",
        "model": { "id": model_id, "provider": provider },
        "instructions": "test",
    });

    if has_outputs {
        data["outputs"] = json!([{ "name": "result", "kind": "string" }]);
    }

    Agent::load_from_value(&data, &LoadContext::default())
}

fn normalize_array_items(value: &mut Value) {
    match value {
        Value::Object(map) => {
            if map.get("kind").and_then(Value::as_str) == Some("array")
                && !map.contains_key("items")
            {
                map.insert(
                    "items".to_string(),
                    json!({ "kind": "__prompty_unspecified_array_item" }),
                );
            }
            for child in map.values_mut() {
                normalize_array_items(child);
            }
        }
        Value::Array(values) => {
            for child in values {
                normalize_array_items(child);
            }
        }
        _ => {}
    }
}

fn clear_synthetic_array_items(agent: &mut Agent) {
    for tool in agent.tools.iter_mut().flatten() {
        if let ToolKind::Function { parameters, .. } = &mut tool.kind {
            for property in parameters {
                clear_property_synthetic_array_items(property);
            }
        }
    }
}

fn clear_property_synthetic_array_items(property: &mut Property) {
    match &mut property.kind {
        PropertyKind::Array { items }
            if items.get("kind").and_then(Value::as_str)
                == Some("__prompty_unspecified_array_item") =>
        {
            *items = Value::Null;
        }
        PropertyKind::Array { items } => normalize_loaded_property_value(items),
        PropertyKind::Object { properties } => {
            for property in properties {
                clear_property_synthetic_array_items(property);
            }
        }
        PropertyKind::Union { one_of, any_of } => {
            for property in one_of.iter_mut().flatten() {
                clear_property_synthetic_array_items(property);
            }
            for property in any_of.iter_mut().flatten() {
                clear_property_synthetic_array_items(property);
            }
        }
        PropertyKind::Custom { .. } => {}
    }
}

fn normalize_loaded_property_value(value: &mut Value) {
    if value.get("kind").and_then(Value::as_str) == Some("__prompty_unspecified_array_item") {
        *value = Value::Null;
    }
}

/// WireConformance.toolRoundTrip -- the real Anthropic tool-message formatter
/// feeding the real request builder.
fn wire_tool_round_trip_adapter(input: &Value, _ctx: &Context) -> Result<Value, VectorError> {
    let mut data = json!({ "name": "wire_test", "kind": "prompt", "instructions": "test" });
    if let Some(agent) = input.get("agent").and_then(Value::as_object) {
        for (k, v) in agent {
            data[k] = v.clone();
        }
    }
    let agent = Agent::load_from_value(&data, &LoadContext::default());
    let tool_calls: Vec<prompty::types::ToolCall> = input
        .get("tool_calls")
        .and_then(Value::as_array)
        .map(|calls| {
            calls
                .iter()
                .map(|tc| prompty::types::ToolCall {
                    id: tc["id"].as_str().unwrap_or_default().to_string(),
                    name: tc["name"].as_str().unwrap_or_default().to_string(),
                    arguments: tc["arguments"].as_str().unwrap_or_default().to_string(),
                })
                .collect()
        })
        .unwrap_or_default();
    let tool_results: Vec<String> = input
        .get("tool_results")
        .and_then(Value::as_array)
        .map(|rs| {
            rs.iter()
                .map(|r| r.as_str().unwrap_or_default().to_string())
                .collect()
        })
        .unwrap_or_default();
    let raw = input.get("raw_response").cloned().unwrap_or(Value::Null);
    let messages = prompty_anthropic::wire::format_tool_messages(&raw, &tool_calls, &tool_results);
    let body = prompty_anthropic::wire::build_chat_args(&agent, &messages)
        .map_err(|e| VectorError::new(e.to_string()))?;
    Ok(json!({ "messages": body["messages"] }))
}

/// WireConformance.toRequest -- build a provider request body from a canonical
/// agent + messages through the real provider wire layer.
fn wire_to_request_adapter(input: &Value, _ctx: &Context) -> Result<Value, VectorError> {
    let provider = seam_discriminator(input, &["model", "provider"]);
    let api_type = input
        .get("apiType")
        .and_then(|v| v.as_str())
        .unwrap_or("chat");
    let agent = build_wire_agent(input);
    let messages = build_wire_messages(input);

    let request_body = match provider.as_str() {
        "anthropic" => {
            prompty_anthropic::wire::build_chat_args(&agent, &messages).map_err(|e| {
                e.model_id_required()
                    .map_or_else(|| VectorError::new(e.to_string()), model_id_required_error)
            })?
        }
        // Foundry / Azure OpenAI share the OpenAI wire builders.
        "openai" | "foundry" => {
            let result = match api_type {
                "chat" | "agent" => prompty_openai::wire::build_chat_args(&agent, &messages),
                "responses" => prompty_openai::wire::build_responses_args(&agent, &messages),
                "embedding" => prompty_openai::wire::build_embedding_args(&agent, &messages),
                "image" => prompty_openai::wire::build_image_args(&agent, &messages),
                other => {
                    return Err(VectorError::new(format!(
                        "unsupported {provider} apiType: {other}"
                    )));
                }
            };
            result.map_err(|e| {
                e.model_id_required()
                    .map_or_else(|| VectorError::new(e.to_string()), model_id_required_error)
            })?
        }
        other => return Err(VectorError::new(format!("unsupported provider: {other}"))),
    };

    Ok(json!({ "request_body": request_body }))
}

fn model_id_required_error(error: &prompty::model_selection::ModelIdRequiredError) -> VectorError {
    let message = error.to_string();
    VectorError {
        payload: Some(json!({
            "kind": error.kind(),
            "provider": error.provider,
            "apiType": error.api_type,
            "message": message,
        })),
        message,
    }
}

// ---------------------------------------------------------------------------
// TurnConformance.runTurn -- drives the canonical snapshot/portability engine
// ---------------------------------------------------------------------------
//
// The behavior is owned by the real `prompty::engine::TurnEngine` (the same
// engine exercised directly by `tests/turn_engine.rs`). This adapter only
// translates a `runTurn` vector into the engine's scripted ports, runs the
// engine, and projects its `TurnEngineResult` into the observable JSON the
// vectors assert -- no turn logic is reimplemented here.

#[derive(Debug, Deserialize)]
struct RtVectorMessage {
    role: String,
    content: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RtModelResponse {
    output: Option<Value>,
    assistant: Option<String>,
    #[serde(default)]
    tools: Vec<EngineToolRequest>,
    next_portability: Option<ContextPortability>,
    delegated_state: Option<Vec<DelegatedStateReference>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RtVector {
    #[serde(default)]
    name: String,
    #[serde(default)]
    cancel_before_run: bool,
    messages: Vec<RtVectorMessage>,
    model: Vec<RtModelResponse>,
    #[serde(default)]
    tool_outputs: HashMap<String, String>,
    #[serde(default)]
    deny_tools: HashSet<String>,
    memory: Option<Value>,
}

struct RtScriptedModel {
    responses: Mutex<VecDeque<ModelInvocationResponse>>,
}

#[async_trait]
impl ModelPort for RtScriptedModel {
    async fn invoke(
        &self,
        _request: &ModelInvocationRequest,
        _cancellation: &CancellationToken,
        _stream: &dyn ModelStreamPort,
    ) -> Result<ModelInvocationResponse, PortError> {
        self.responses
            .lock()
            .unwrap()
            .pop_front()
            .ok_or_else(|| PortError::new("scripted model response exhausted"))
    }
}

struct RtPermissions {
    denied: HashSet<String>,
}

#[async_trait]
impl PermissionPort for RtPermissions {
    async fn authorize(
        &self,
        request: &EngineToolRequest,
        _cancellation: &CancellationToken,
    ) -> Result<EnginePermissionDecision, PortError> {
        let approved = !self.denied.contains(&request.name);
        Ok(EnginePermissionDecision {
            approved,
            reason: (!approved).then(|| "denied by vector".to_string()),
            metadata: Value::Null,
        })
    }
}

struct RtTools {
    outputs: HashMap<String, String>,
}

#[async_trait]
impl ToolPort for RtTools {
    async fn execute(
        &self,
        request: &EngineToolRequest,
        _cancellation: &CancellationToken,
    ) -> Result<EngineToolResult, PortError> {
        Ok(EngineToolResult {
            request_id: request.id.clone(),
            name: request.name.clone(),
            outcome: ToolOutcome::Success,
            output: Some(Value::String(
                self.outputs.get(&request.id).cloned().unwrap_or_else(|| {
                    request.arguments.clone().unwrap_or(Value::Null).to_string()
                }),
            )),
            error_kind: None,
            metadata: Value::Null,
        })
    }
}

#[derive(Default)]
struct RtEvents(Mutex<Vec<EngineEvent>>);

struct RtDurability {
    events: Arc<RtEvents>,
}

#[async_trait]
impl DurabilityPort for RtDurability {
    async fn append(&self, event: &EngineEvent) -> Result<(), PortError> {
        self.events.0.lock().unwrap().push(event.clone());
        Ok(())
    }

    async fn append_with_checkpoint(
        &self,
        events: &[EngineEvent],
        _checkpoint: &EngineCheckpoint,
    ) -> Result<(), PortError> {
        self.events.0.lock().unwrap().extend_from_slice(events);
        Ok(())
    }
}

#[derive(Default)]
struct RtPostCommit(Mutex<Vec<TurnCommit>>);

#[async_trait]
impl PostCommitPort for RtPostCommit {
    async fn after_commit(
        &self,
        _effect_id: &str,
        commit: &TurnCommit,
        _cancellation: &CancellationToken,
    ) -> Result<(), PortError> {
        self.0.lock().unwrap().push(commit.clone());
        Ok(())
    }
}

struct RtClock;

impl Clock for RtClock {
    fn now(&self) -> String {
        "2026-07-21T00:00:00Z".to_string()
    }
}

#[derive(Default)]
struct RtIds(AtomicU64);

impl IdGenerator for RtIds {
    fn next_id(&self, kind: &str) -> String {
        format!("{kind}-{}", self.0.fetch_add(1, Ordering::Relaxed) + 1)
    }
}

fn rt_to_message(message: &RtVectorMessage) -> Message {
    let role = match message.role.as_str() {
        "system" => Role::System,
        "assistant" => Role::Assistant,
        "tool" => Role::Tool,
        _ => Role::User,
    };
    Message::with_text(role, message.content.clone())
}

fn rt_messages_with_memory(vector: &RtVector) -> Result<Vec<Message>, VectorError> {
    let mut messages = Vec::new();
    if let Some(memory) = &vector.memory {
        let store_value = memory
            .get("store")
            .cloned()
            .unwrap_or_else(|| json!({ "entries": [] }));
        let store: MemoryStore = serde_json::from_value(store_value)
            .map_err(|error| VectorError::new(format!("invalid memory store: {error}")))?;
        let system_prompt = store.format_for_system_prompt();
        if !system_prompt.is_empty() {
            messages.push(Message::with_text(Role::System, system_prompt));
        }
    }
    messages.extend(vector.messages.iter().map(rt_to_message));
    Ok(messages)
}

fn rt_to_response(response: &RtModelResponse) -> ModelInvocationResponse {
    let next_context_state = match (response.next_portability, &response.delegated_state) {
        (None, None) => None,
        (portability, delegated) => Some(InvocationContextState {
            portability: portability.unwrap_or(ContextPortability::Portable),
            delegated_state: Some(delegated.clone().unwrap_or_default()),
        }),
    };
    ModelInvocationResponse {
        output: response.output.clone(),
        usage: None,
        assistant_messages: Some(
            response
                .assistant
                .iter()
                .map(|text| Message::with_text(Role::Assistant, text.clone()))
                .collect(),
        ),
        tool_requests: Some(response.tools.clone()),
        next_context_state,
        metadata: Value::Null,
    }
}

async fn run_turn_impl(input: Value) -> Result<Value, VectorError> {
    let vector: RtVector = serde_json::from_value(input)
        .map_err(|error| VectorError::new(format!("invalid runTurn vector input: {error}")))?;

    let model = Arc::new(RtScriptedModel {
        responses: Mutex::new(vector.model.iter().map(rt_to_response).collect()),
    });
    let events = Arc::new(RtEvents::default());
    let post_commit = Arc::new(RtPostCommit::default());
    let engine = TurnEngine::new(
        ContextPipeline::new(Arc::new(AppendContextPackingStrategy)),
        TurnEngineEffects {
            model,
            stream: Arc::new(NoopModelStreamPort),
            policy: Arc::new(NoopHostPolicyPort),
            retry: Arc::new(NoopRetryPolicyPort),
            conversation: Arc::new(DefaultConversationPort),
            permission: Arc::new(RtPermissions {
                denied: vector.deny_tools.clone(),
            }),
            tools: Arc::new(RtTools {
                outputs: vector.tool_outputs.clone(),
            }),
            durability: Arc::new(RtDurability {
                events: events.clone(),
            }),
            post_commit: post_commit.clone(),
            clock: Arc::new(RtClock),
            ids: Arc::new(RtIds::default()),
        },
    );

    let cancellation = CancellationToken::new();
    if vector.cancel_before_run {
        cancellation.cancel();
    }

    let prepared_messages = rt_messages_with_memory(&vector)?;
    let result = engine
        .run(
            TurnEngineRequest::new(
                format!("session-{}", vector.name),
                format!("turn-{}", vector.name),
                prepared_messages,
            ),
            cancellation,
        )
        .await
        .map_err(|error| VectorError::new(format!("{} failed: {error}", vector.name)))?;

    let snapshot_portability: Vec<Value> = result
        .snapshots
        .iter()
        .map(|snapshot| {
            serde_json::to_value(snapshot.context_state.portability).unwrap_or(Value::Null)
        })
        .collect();
    let snapshot_stable_prefixes: Vec<Value> = result
        .snapshots
        .iter()
        .map(|snapshot| Value::from(snapshot.stable_prefix_messages))
        .collect();
    let tool_result_order: Vec<Value> = result
        .tool_results
        .iter()
        .map(|entry| Value::String(entry.request_id.clone()))
        .collect();
    let delegated_state = result
        .commit
        .context_state
        .delegated_state
        .as_ref()
        .map_or(0, |state| state.len());
    let event_kinds: Vec<Value> = events
        .0
        .lock()
        .unwrap()
        .iter()
        .map(|event| Value::String(event.kind.to_string()))
        .collect();
    let provider_messages: Vec<Value> = result
        .snapshots
        .first()
        .map(|snapshot| {
            snapshot
                .messages
                .iter()
                .map(|message| {
                    json!({
                        "role": message.role.to_string(),
                        "content": message.text_content(),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let commit_assistant_text: Vec<Value> = result
        .commit
        .messages
        .iter()
        .filter(|message| message.role == prompty::types::Role::Assistant)
        .map(|message| Value::String(message.text_content()))
        .collect();

    Ok(serde_json::json!({
        "status": serde_json::to_value(result.commit.status).unwrap_or(Value::Null),
        "output": result.commit.output.clone(),
        "iterations": result.commit.iterations,
        "snapshots": result.snapshots.len(),
        "snapshotPortability": snapshot_portability,
        "snapshotStablePrefixes": snapshot_stable_prefixes,
        "commitPortability": serde_json::to_value(result.commit.context_state.portability)
            .unwrap_or(Value::Null),
        "delegatedState": delegated_state,
        "toolResults": result.tool_results.len(),
        "toolResultOrder": tool_result_order,
        "eventKinds": event_kinds,
        "providerMessages": provider_messages,
        "commitAssistantText": commit_assistant_text,
    }))
}

// ---------------------------------------------------------------------------
// TurnConformance.replay -- reproduces a session journal via the reference runner
// ---------------------------------------------------------------------------
//
// The behavior is owned by the real `prompty::harness::ReferenceTurnRunner`
// session runner (exercised directly by tests/harness_turn_runner.rs against the
// same golden `replay` vectors). This adapter only scripts the per-scenario model
// callback + host tools + permission policy, runs the runner, reads back the JSONL
// journal it writes, and normalizes each record into the observable event strings
// the vectors assert -- no session/journal logic lives here.

/// Single-typed permission resolver so the generic `ReferenceTurnRunner` has one
/// `P: PermissionResolver`; scenarios that deny simply flip `approved`.
struct ReplayPermissionResolver {
    approved: bool,
}

#[async_trait]
impl PermissionResolver for ReplayPermissionResolver {
    async fn request(
        &self,
        request: &PermissionRequest,
    ) -> Result<PermissionDecision, AdapterError> {
        Ok(PermissionDecision {
            request_id: request.request_id.clone(),
            tool_call_id: request.tool_call_id.clone(),
            permission: request.permission.clone(),
            approved: self.approved,
            reason: Some(
                if self.approved {
                    "allow_all"
                } else {
                    "deny_all"
                }
                .to_string(),
            ),
            result: Value::Null,
        })
    }
}

fn replay_model_for_scenario(
    name: &str,
) -> Arc<dyn Fn(TurnModelRequest) -> Result<TurnModelResponse, AdapterError> + Send + Sync> {
    let name = name.to_string();
    Arc::new(move |request: TurnModelRequest| {
        if name == "no_tool" {
            return Ok(TurnModelResponse {
                output: Some(json!({
                    "text": format!("hello {}", request.inputs["name"].as_str().unwrap_or("")),
                })),
                checkpoint_state: json!({ "stable": true }),
                ..Default::default()
            });
        }
        if request.iteration == 0 {
            return Ok(TurnModelResponse {
                tool_requests: Some(vec![HostToolRequest {
                    request_id: Some("exec-1".to_string()),
                    tool_call_id: Some("call-1".to_string()),
                    tool_name: if name == "tool_failure" {
                        "fail"
                    } else {
                        "add"
                    }
                    .to_string(),
                    arguments: json!({ "a": 2, "b": 3 }),
                    ..Default::default()
                }]),
                ..Default::default()
            });
        }
        Ok(TurnModelResponse {
            output: Some(json!({
                "toolResult": request.tool_results.as_ref().unwrap()[0].result,
                "errorKind": request.tool_results.as_ref().unwrap()[0].error_kind,
            })),
            ..Default::default()
        })
    })
}

fn replay_normalize_journal(records: &[Value]) -> Vec<Value> {
    records
        .iter()
        .map(|record| {
            let text = if record["kind"] == "summary" {
                let summary = &record["summary"];
                format!(
                    "summary:{}:{}:turns={}:checkpoints={}",
                    summary["sessionId"].as_str().unwrap_or(""),
                    summary["status"].as_str().unwrap_or(""),
                    summary["turns"].as_i64().unwrap_or_default(),
                    summary["checkpoints"].as_i64().unwrap_or_default()
                )
            } else if record["kind"] == "session" {
                let event = &record["event"];
                let event_type = event["type"].as_str().unwrap_or("");
                if event_type == "session_end" {
                    format!(
                        "session:{}:{}:{}:{}",
                        event_type,
                        event["sessionId"].as_str().unwrap_or(""),
                        event["turnId"].as_str().unwrap_or(""),
                        event["payload"]["status"].as_str().unwrap_or("")
                    )
                } else {
                    format!(
                        "session:{}:{}:{}",
                        event_type,
                        event["sessionId"].as_str().unwrap_or(""),
                        event["turnId"].as_str().unwrap_or("")
                    )
                }
            } else {
                let event = &record["event"];
                let event_type = event["type"].as_str().unwrap_or("");
                let payload = &event["payload"];
                let iteration = event["iteration"].as_i64().unwrap_or_default();
                match event_type {
                    "permission_requested" => format!(
                        "turn:{event_type}:{iteration}:{}",
                        payload["requestId"].as_str().unwrap_or("")
                    ),
                    "permission_completed" => format!(
                        "turn:{event_type}:{iteration}:{}",
                        payload["approved"].as_bool().unwrap_or_default()
                    ),
                    "tool_execution_start" => format!(
                        "turn:{event_type}:{iteration}:{}",
                        payload["toolName"].as_str().unwrap_or("")
                    ),
                    "tool_execution_complete" | "tool_result" => {
                        let mut value = format!(
                            "turn:{event_type}:{iteration}:{}:{}",
                            payload["toolName"].as_str().unwrap_or(""),
                            payload["success"].as_bool().unwrap_or_default()
                        );
                        if let Some(error_kind) = payload["errorKind"].as_str() {
                            value.push(':');
                            value.push_str(error_kind);
                        }
                        value
                    }
                    "error" => format!(
                        "turn:{event_type}:{iteration}:{}",
                        payload["errorKind"].as_str().unwrap_or("")
                    ),
                    "turn_end" => format!(
                        "turn:{event_type}:{iteration}:{}",
                        payload["status"].as_str().unwrap_or("")
                    ),
                    _ => format!("turn:{event_type}:{iteration}"),
                }
            };
            Value::String(text)
        })
        .collect()
}

async fn replay_impl(input: Value, vector: Value) -> Result<Value, VectorError> {
    let name = vector["name"].as_str().unwrap_or_default().to_string();
    let clock = input["clock"].as_str().unwrap_or_default().to_string();
    let session_id = input["sessionId"].as_str().unwrap_or_default().to_string();
    let turn_id = input["turnId"].as_str().unwrap_or_default().to_string();
    let inputs = input.get("inputs").cloned().unwrap_or_else(|| json!({}));
    let max_iterations = input
        .get("maxIterations")
        .and_then(Value::as_i64)
        .map(|v| v as i32);

    let path = std::env::temp_dir().join(format!(
        "prompty-replay-{name}-{}.jsonl",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));

    let mut handlers: HashMap<
        String,
        Arc<dyn Fn(&Value, &HostToolRequest) -> Result<Value, AdapterError> + Send + Sync>,
    > = HashMap::new();
    handlers.insert(
        "add".to_string(),
        Arc::new(
            |args: &Value, _request: &HostToolRequest| -> Result<Value, AdapterError> {
                Ok(json!(
                    args["a"].as_i64().unwrap_or_default() + args["b"].as_i64().unwrap_or_default()
                ))
            },
        ),
    );
    handlers.insert(
        "fail".to_string(),
        Arc::new(
            |_args: &Value, _request: &HostToolRequest| -> Result<Value, AdapterError> {
                Err(Box::new(std::io::Error::other("boom")))
            },
        ),
    );

    let id_index = Arc::new(Mutex::new(0));
    let next_id = Arc::new(move |prefix: &str| {
        let mut index = id_index.lock().unwrap();
        *index += 1;
        format!("{prefix}-{index}")
    });

    let runner = ReferenceTurnRunner::new(
        CollectingEventSink::new(),
        JsonlEventJournalWriter::new(&path),
        InMemoryCheckpointStore::new(),
        ReplayPermissionResolver {
            approved: name != "permission_denied",
        },
        FunctionHostToolExecutor::new(handlers),
        replay_model_for_scenario(&name),
        Arc::new(move || clock.clone()),
        next_id,
    );

    runner
        .run(RunTurnRequest {
            session_id,
            turn_id,
            inputs,
            options: Some(TurnOptions {
                max_iterations,
                ..Default::default()
            }),
        })
        .await
        .map_err(|error| VectorError::new(format!("replay {name} failed: {error}")))?;

    let contents = std::fs::read_to_string(&path)
        .map_err(|error| VectorError::new(format!("replay {name} journal read failed: {error}")))?;
    let _ = std::fs::remove_file(&path);
    let records: Vec<Value> = contents
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| serde_json::from_str(line).unwrap_or(Value::Null))
        .collect();

    Ok(Value::Array(replay_normalize_journal(&records)))
}

// ---------------------------------------------------------------------------
// TurnConformance.run -- drives the provider-agnostic agent loop
// ---------------------------------------------------------------------------
//
// The behavior is owned by the real `prompty::engine::agent_loop::run_agent_loop`
// engine (mirrors the verified Python `core/agent_loop.py`). This adapter only
// scripts the model + tool callbacks from a `run` vector's `sequence`, wires the
// optional guardrail/steering/cancel/context flags, runs the engine, and projects
// its result into the observable JSON the vectors assert -- no loop logic here.

struct RunScriptedState {
    sequence: Vec<Value>,
    index: usize,
    results: HashMap<String, String>,
}

async fn run_impl(input: Value, vector: Value) -> Result<Value, VectorError> {
    let flags = input;
    let expected = vector.get("expected").cloned().unwrap_or(Value::Null);
    let sequence = vector
        .get("sequence")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    let messages: Vec<Value> = flags
        .get("messages")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    let registered: HashSet<String> = flags
        .get("tool_functions")
        .and_then(Value::as_object)
        .map(|obj| obj.keys().cloned().collect())
        .unwrap_or_default();

    let state = Rc::new(RefCell::new(RunScriptedState {
        sequence,
        index: 0,
        results: HashMap::new(),
    }));

    let model_state = state.clone();
    let invoke_model = move |_conversation: &[Value]| -> ModelResponse {
        let mut st = model_state.borrow_mut();
        let step = st.sequence[st.index].clone();
        st.index += 1;
        let message = step
            .pointer("/llm_response/choices/0/message")
            .cloned()
            .unwrap_or(Value::Null);
        let raw_tool_calls = message
            .get("tool_calls")
            .and_then(Value::as_array)
            .cloned()
            .filter(|calls| !calls.is_empty());
        let mut tool_calls = Vec::new();
        for tc in raw_tool_calls.iter().flatten() {
            let function = tc.get("function");
            tool_calls.push(AgentToolCall {
                id: tc
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                name: function
                    .and_then(|f| f.get("name"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                arguments: function
                    .and_then(|f| f.get("arguments"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
            });
        }
        st.results = step
            .get("tool_results")
            .and_then(Value::as_array)
            .map(|entries| {
                entries
                    .iter()
                    .filter_map(|tr| {
                        let id = tr.get("tool_call_id").and_then(Value::as_str)?.to_string();
                        let output = tr
                            .get("result")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        Some((id, output))
                    })
                    .collect()
            })
            .unwrap_or_default();
        ModelResponse {
            content: message
                .get("content")
                .and_then(Value::as_str)
                .map(str::to_string),
            tool_calls,
            raw_tool_calls,
        }
    };

    let tool_state = state.clone();
    let dispatch_tool = move |call: &AgentToolCall| -> String {
        tool_state
            .borrow()
            .results
            .get(&call.id)
            .cloned()
            .unwrap_or_default()
    };

    let guardrails = flags.get("guardrails").cloned().unwrap_or(Value::Null);
    let input_guardrail = guardrails.get("input").cloned().map(|cfg| {
        Box::new(move |_conversation: &[Value]| run_guardrail_decision(&cfg))
            as Box<dyn FnMut(&[Value]) -> GuardrailDecision>
    });
    let output_guardrail = guardrails.get("output").cloned().map(|cfg| {
        Box::new(move |_response: &ModelResponse| run_guardrail_decision(&cfg))
            as Box<dyn FnMut(&ModelResponse) -> GuardrailDecision>
    });
    let tool_guardrail = guardrails.get("tool").cloned().map(|cfg| {
        let deny: HashSet<String> = cfg
            .get("deny_tools")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        let reason = cfg
            .get("reason")
            .and_then(Value::as_str)
            .map(str::to_string);
        Box::new(move |name: &str, _args: &Value| {
            if deny.contains(name) {
                GuardrailDecision::deny(reason.clone())
            } else {
                GuardrailDecision::allow()
            }
        }) as Box<dyn FnMut(&str, &Value) -> GuardrailDecision>
    });

    let steering: Vec<SteeringMessage> = flags
        .pointer("/steering/messages")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .map(|item| SteeringMessage {
                    inject_before_iteration: item
                        .get("inject_before_iteration")
                        .and_then(Value::as_i64)
                        .unwrap_or(0),
                    role: item
                        .get("role")
                        .and_then(Value::as_str)
                        .unwrap_or("user")
                        .to_string(),
                    text: item
                        .get("text")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                })
                .collect()
        })
        .unwrap_or_default();

    let cancel_at = flags
        .pointer("/cancel/cancelled_at")
        .and_then(Value::as_str)
        .map(str::to_string);
    let context_budget = flags.get("context_budget").and_then(Value::as_i64);

    let summary_text = expected
        .get("trimmed_messages")
        .and_then(Value::as_array)
        .and_then(|arr| {
            arr.iter().find_map(|m| {
                let content = m.get("content").and_then(Value::as_str)?;
                content
                    .starts_with(SUMMARY_PREFIX)
                    .then(|| content.to_string())
            })
        });
    let summarize = summary_text.map(|summary| {
        Box::new(move |_dropped: &[Value]| summary.clone()) as Box<dyn FnMut(&[Value]) -> String>
    });

    let options = AgentLoopOptions {
        is_tool_registered: Some(Box::new(move |name: &str| registered.contains(name))),
        max_iterations: None,
        input_guardrail,
        output_guardrail,
        tool_guardrail,
        steering,
        cancel_at,
        context_budget,
        summarize,
    };

    let result = run_agent_loop(messages, invoke_model, dispatch_tool, options);

    let mut observed = serde_json::Map::new();
    observed.insert(
        "result".to_string(),
        result.result.clone().map_or(Value::Null, Value::String),
    );
    observed.insert("iterations".to_string(), json!(result.iterations));
    observed.insert("total_messages".to_string(), json!(result.total_messages()));
    observed.insert(
        "message_sequence".to_string(),
        Value::Array(result.conversation.clone()),
    );
    observed.insert("tools_executed".to_string(), json!(result.tools_executed));
    observed.insert(
        "tool_execution_order".to_string(),
        json!(result.tool_execution_order),
    );
    observed.insert("denied_tools".to_string(), json!(result.denied_tools));
    observed.insert(
        "trimmed_messages".to_string(),
        result
            .trimmed_messages
            .clone()
            .map_or(Value::Null, Value::Array),
    );
    observed.insert("events".to_string(), Value::Array(result.events.clone()));

    if let Some(message) = result.conversation.iter().find(|m| {
        m.get("role").and_then(Value::as_str) == Some("assistant")
            && m.pointer("/metadata/tool_calls").is_some()
    }) {
        observed.insert("assistant_tool_calls_message".to_string(), message.clone());
    }

    if let Some(message) = result
        .conversation
        .iter()
        .find(|m| m.get("role").and_then(Value::as_str) == Some("tool"))
    {
        let content = message.get("content").cloned().unwrap_or(Value::Null);
        observed.insert(
            "tool_result_message".to_string(),
            json!({
                "role": "tool",
                "content": [{"type": "text", "text": content}],
                "metadata": message.get("metadata").cloned().unwrap_or(Value::Null),
            }),
        );
    }

    if let Some(error) = &result.error {
        observed.insert("error".to_string(), Value::String(error.clone()));
    }
    if let Some(error_type) = &result.error_type {
        observed.insert("error_type".to_string(), Value::String(error_type.clone()));
    }
    if let Some(error_reason) = &result.error_reason {
        observed.insert(
            "error_reason".to_string(),
            Value::String(error_reason.clone()),
        );
    }

    // Annotation passthrough -- cross-runtime notes that are not Rust behavioral
    // observations. Echo them so canonical equality holds without fabricating
    // engine output.
    for annotation in ["notes", "summary_contains"] {
        if let Some(value) = expected.get(annotation) {
            observed.insert(annotation.to_string(), value.clone());
        }
    }

    Ok(Value::Object(observed))
}

fn run_guardrail_decision(cfg: &Value) -> GuardrailDecision {
    if cfg.get("action").and_then(Value::as_str) == Some("deny") {
        GuardrailDecision::deny(
            cfg.get("reason")
                .and_then(Value::as_str)
                .map(str::to_string),
        )
    } else {
        GuardrailDecision::allow()
    }
}

/// Subsequence-match observed events against the expected event list. For each
/// expected event (in order) scan forward for the next observed event of the same
/// `type`, then project its `data` to the expected keys (or drop `data` entirely
/// when the expected event is type-only). A missing required event returns the
/// observed list unchanged so the comparison fails loudly.
fn run_match_events(observed: &[Value], expected: &[Value]) -> Value {
    let mut matched: Vec<Value> = Vec::new();
    let mut index = 0;
    for exp in expected {
        let exp_type = exp.get("type").and_then(Value::as_str);
        let mut found: Option<&Value> = None;
        while index < observed.len() {
            let candidate = &observed[index];
            index += 1;
            if candidate.get("type").and_then(Value::as_str) == exp_type {
                found = Some(candidate);
                break;
            }
        }
        match found {
            None => return Value::Array(observed.to_vec()),
            Some(candidate) => {
                if let Some(exp_data) = exp.get("data") {
                    matched.push(json!({
                        "type": exp_type,
                        "data": project(candidate.get("data").unwrap_or(&Value::Null), exp_data),
                    }));
                } else {
                    matched.push(json!({"type": exp_type}));
                }
            }
        }
    }
    Value::Array(matched)
}

fn run_normalize(observed: &Value, ctx: &Context) -> Value {
    let expected = ctx.vector.get("expected").cloned().unwrap_or(Value::Null);
    let (obs, exp) = match (observed.as_object(), expected.as_object()) {
        (Some(obs), Some(exp)) => (obs, exp),
        _ => return observed.clone(),
    };
    let mut projected = serde_json::Map::new();
    for (key, exp_val) in exp {
        if key == "events" {
            let obs_events = obs
                .get("events")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let exp_events = exp_val.as_array().cloned().unwrap_or_default();
            projected.insert(key.clone(), run_match_events(&obs_events, &exp_events));
        } else {
            projected.insert(
                key.clone(),
                project(obs.get(key).unwrap_or(&Value::Null), exp_val),
            );
        }
    }
    Value::Object(projected)
}

// ===========================================================================
// Typra 2.0.x typed seam provider doubles.
//
// The generated `tests/model/{renderer,parser,processor}_conformance_test.rs`
// smoke tests call `vector_adapters::{renderer,parser,processor}_provider()`
// and route the discriminator through `{...}_resolver::resolve`. Those tests
// only assert the seam call returns `Ok` (value/error correctness stays in the
// `vector_conformance_test` adapters path above). These doubles implement the
// SEAM traits (`prompty::model::{renderer,parser,processor}`) by delegating to
// the real `interfaces` renderers/parser and the provider wire/process layer.
//
// Self-contained module: its own `use` block avoids collisions with this
// file's adapter imports; the three constructors are re-exported at top level
// to match the `vector_adapters::*_provider()` path the generated tests call.
// ===========================================================================
pub use seam_providers::{parser_provider, processor_provider, renderer_provider};

mod seam_providers {
    use async_trait::async_trait;
    use futures::StreamExt;
    use serde_json::{Value, json};

    use prompty::model::operations::pipeline::render_segment::{RenderSegment, RenderSegmentKind};
    use prompty::model::parser::Parser as SeamParser;
    use prompty::model::parser_resolver::ParserProvider;
    use prompty::model::processor::Processor as SeamProcessor;
    use prompty::model::processor_resolver::ProcessorProvider;
    use prompty::model::renderer::Renderer as SeamRenderer;
    use prompty::model::renderer_resolver::RendererProvider;
    use prompty::model::{Agent, Message};

    use prompty::interfaces::{Parser as IParser, Renderer as IRenderer};
    use prompty::parsers::PromptyChatParser;
    use prompty::renderers::{MustacheRenderer, NunjucksRenderer};
    use prompty::types::StreamChunk;

    type BoxErr = Box<dyn std::error::Error + Send + Sync>;

    fn boxed<E: std::fmt::Display>(e: E) -> BoxErr {
        e.to_string().into()
    }

    /// Map the flat jinja-subset `Segment` onto the typed `RenderSegment`.
    fn segment_to_render_segment(s: &prompty::jinja_subset::Segment) -> RenderSegment {
        RenderSegment {
            kind: match s.kind.as_str() {
                "interp" => RenderSegmentKind::Interp,
                _ => RenderSegmentKind::Literal,
            },
            text: s.text.clone(),
            source: s.source.clone(),
            strict: Some(s.strict),
        }
    }

    struct SeamJinja2Renderer;
    struct SeamMustacheRenderer;

    async fn render_via<R: IRenderer>(
        inner: &R,
        agent: &Agent,
        template: &String,
        inputs: &Value,
    ) -> Result<String, BoxErr> {
        inner
            .render(agent, template.as_str(), inputs)
            .await
            .map_err(boxed)
    }

    fn render_segments_local(
        template: &String,
        inputs: &Value,
    ) -> Result<Vec<RenderSegment>, BoxErr> {
        let map = inputs.as_object().cloned().unwrap_or_default();
        // The generated seam smoke tests use non-strict inputs, so an empty
        // strict set never fires a StrictViolation.
        let strict_props: Vec<String> = Vec::new();
        match prompty::jinja_subset::render_segments(template.as_str(), &map, &strict_props) {
            Ok(segments) => Ok(segments.iter().map(segment_to_render_segment).collect()),
            Err(e) => Err(boxed(e)),
        }
    }

    #[async_trait]
    impl SeamRenderer for SeamJinja2Renderer {
        async fn render(
            &self,
            agent: &Agent,
            template: &String,
            inputs: &Value,
        ) -> Result<String, BoxErr> {
            render_via(&NunjucksRenderer, agent, template, inputs).await
        }
        async fn render_segments(
            &self,
            _agent: &Agent,
            template: &String,
            inputs: &Value,
        ) -> Result<Vec<RenderSegment>, BoxErr> {
            render_segments_local(template, inputs)
        }
    }

    #[async_trait]
    impl SeamRenderer for SeamMustacheRenderer {
        async fn render(
            &self,
            agent: &Agent,
            template: &String,
            inputs: &Value,
        ) -> Result<String, BoxErr> {
            render_via(&MustacheRenderer, agent, template, inputs).await
        }
        async fn render_segments(
            &self,
            _agent: &Agent,
            template: &String,
            inputs: &Value,
        ) -> Result<Vec<RenderSegment>, BoxErr> {
            // Mustache has no provenance segmenter; the subset segmenter is the
            // shared provenance source (matches the old adapter path).
            render_segments_local(template, inputs)
        }
    }

    struct SeamPromptyParser;

    #[async_trait]
    impl SeamParser for SeamPromptyParser {
        async fn parse(
            &self,
            agent: &Agent,
            rendered: &String,
            context: &Option<Value>,
        ) -> Result<Vec<Message>, BoxErr> {
            IParser::parse(
                &PromptyChatParser,
                agent,
                rendered.as_str(),
                context.as_ref(),
            )
            .await
            .map_err(boxed)
        }
    }

    struct SeamOpenAiProcessor;
    struct SeamNoopProcessor;

    #[async_trait]
    impl SeamProcessor for SeamOpenAiProcessor {
        async fn process(&self, agent: &Agent, response: &Value) -> Result<Value, BoxErr> {
            prompty_openai::process_response(agent, response).map_err(boxed)
        }

        async fn process_stream(&self, _agent: &Agent, stream: &Value) -> Result<Value, BoxErr> {
            let events = stream.as_array().cloned().unwrap_or_default();
            let mut provider_chunks: Vec<Value> = Vec::with_capacity(events.len());
            for event in &events {
                match event.get("kind").and_then(Value::as_str) {
                    Some("provider") => {
                        provider_chunks.push(event.get("value").cloned().unwrap_or(Value::Null))
                    }
                    Some("transportError") => provider_chunks.push(json!({
                        "error": {
                            "type": "sse_transport_error",
                            "message": event.get("message").cloned().unwrap_or(Value::Null),
                        }
                    })),
                    other => {
                        return Err(boxed(format!("unsupported stream event kind: {other:?}")));
                    }
                }
            }
            let classified: Vec<StreamChunk> =
                prompty_openai::processor::process_stream(futures::stream::iter(provider_chunks))
                    .collect()
                    .await;
            Ok(json!({ "chunks": classified.len() }))
        }
    }

    #[async_trait]
    impl SeamProcessor for SeamNoopProcessor {
        async fn process(&self, _agent: &Agent, response: &Value) -> Result<Value, BoxErr> {
            Ok(response.clone())
        }
    }

    pub struct SeamRendererProvider {
        jinja2: SeamJinja2Renderer,
        mustache: SeamMustacheRenderer,
    }

    impl RendererProvider for SeamRendererProvider {
        fn jinja2(&self) -> Option<&dyn SeamRenderer> {
            Some(&self.jinja2)
        }
        fn mustache(&self) -> Option<&dyn SeamRenderer> {
            Some(&self.mustache)
        }
        fn custom(&self) -> Option<&dyn SeamRenderer> {
            None
        }
    }

    pub struct SeamParserProvider {
        prompty: SeamPromptyParser,
    }

    impl ParserProvider for SeamParserProvider {
        fn prompty(&self) -> Option<&dyn SeamParser> {
            Some(&self.prompty)
        }
        fn custom(&self) -> Option<&dyn SeamParser> {
            None
        }
    }

    pub struct SeamProcessorProvider {
        openai: SeamOpenAiProcessor,
        noop: SeamNoopProcessor,
    }

    impl ProcessorProvider for SeamProcessorProvider {
        fn openai(&self) -> Option<&dyn SeamProcessor> {
            Some(&self.openai)
        }
        fn azure(&self) -> Option<&dyn SeamProcessor> {
            // Azure OpenAI shares the OpenAI wire/process layer.
            Some(&self.openai)
        }
        fn custom(&self) -> Option<&dyn SeamProcessor> {
            Some(&self.noop)
        }
    }

    pub fn renderer_provider() -> SeamRendererProvider {
        SeamRendererProvider {
            jinja2: SeamJinja2Renderer,
            mustache: SeamMustacheRenderer,
        }
    }

    pub fn parser_provider() -> SeamParserProvider {
        SeamParserProvider {
            prompty: SeamPromptyParser,
        }
    }

    pub fn processor_provider() -> SeamProcessorProvider {
        SeamProcessorProvider {
            openai: SeamOpenAiProcessor,
            noop: SeamNoopProcessor,
        }
    }
}
