//! Regression tests: a tool-calling or streaming `turn()` must leave ample
//! headroom on the 1 MiB Windows main-thread stack in debug builds.
//!
//! `#[tokio::main]` polls the root future on the main thread. Unoptimised
//! builds give every inlined `.await` its own stack slots for the callee's
//! state machine, so the turn engine's poll frames once needed ~840 KiB and
//! real workloads (TLS, tracing, larger payloads) overflowed the main thread.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::Once;

use prompty::{ToolHandler, TurnOptions};
use serde_json::{Value, json};

/// Half of the Windows main-thread stack, so a turn keeps at least 512 KiB of
/// headroom for the host application, TLS and tracing.
const TURN_STACK_BUDGET: usize = 512 * 1024;

/// Upper bound for the public turn futures; the engine's per-step futures are
/// heap-allocated, so the root future only holds the turn's own locals.
const MAX_TURN_FUTURE_BYTES: usize = 8 * 1024;

static REGISTER: Once = Once::new();

fn register() {
    REGISTER.call_once(|| {
        prompty::register_defaults();
        prompty_openai::register();
    });
}

/// Serve the given HTTP bodies, one per connection, from a background thread.
fn serve(responses: Vec<(&'static str, String)>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for (content_type, body) in responses {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream);
            let mut content_length = 0;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line == "\r\n" || line.is_empty() {
                    break;
                }
                if let Some((name, value)) = line.split_once(':')
                    && name.eq_ignore_ascii_case("content-length")
                {
                    content_length = value.trim().parse().unwrap();
                }
            }
            let mut request_body = vec![0; content_length];
            reader.read_exact(&mut request_body).unwrap();
            let mut stream = reader.into_inner();
            write!(
                stream,
                "HTTP/1.1 200 OK\r\ncontent-type: {content_type}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
            stream.flush().unwrap();
        }
    });
    format!("http://{address}")
}

fn write_prompty(name: &str, endpoint: &str, stream: bool) -> std::path::PathBuf {
    let path = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}.prompty"));
    let options = if stream {
        "  options:\n    additionalProperties:\n      stream: true\n"
    } else {
        ""
    };
    std::fs::write(
        &path,
        format!(
            "---\nname: {name}\nmodel:\n  id: gpt-test\n  provider: openai\n  apiType: chat\n  connection:\n    kind: key\n    endpoint: {endpoint}\n    apiKey: sk-test\n{options}tools:\n  - name: get_weather\n    kind: function\n    description: Get the weather\n    parameters:\n      - name: city\n        kind: string\n---\nsystem:\nYou are a weather bot.\n\nuser:\nWhat is the weather in Seattle?\n"
        ),
    )
    .unwrap();
    path
}

fn weather_options() -> TurnOptions {
    TurnOptions::builder()
        .tool(
            "get_weather",
            ToolHandler::Sync(Box::new(|_| Ok("72F and sunny".to_string()))),
        )
        .build()
}

fn chat_completion(message: Value, finish_reason: &str) -> String {
    json!({
        "id": "chatcmpl-1",
        "object": "chat.completion",
        "model": "gpt-test",
        "choices": [{ "index": 0, "message": message, "finish_reason": finish_reason }],
        "usage": { "prompt_tokens": 1, "completion_tokens": 1, "total_tokens": 2 }
    })
    .to_string()
}

fn sse(chunks: &[Value]) -> String {
    let mut body: String = chunks
        .iter()
        .map(|chunk| format!("data: {chunk}\n\n"))
        .collect();
    body.push_str("data: [DONE]\n\n");
    body
}

/// Run `turn_from_path` on a thread limited to [`TURN_STACK_BUDGET`].
fn turn_within_stack_budget(path: std::path::PathBuf) -> Value {
    std::thread::Builder::new()
        .name("turn-stack-budget".into())
        .stack_size(TURN_STACK_BUDGET)
        .spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap()
                .block_on(prompty::turn_from_path(path, None, Some(weather_options())))
        })
        .unwrap()
        .join()
        .expect("turn panicked within the stack budget")
        .expect("turn failed")
}

#[test]
fn tool_turn_fits_stack_budget() {
    register();
    let endpoint = serve(vec![
        (
            "application/json",
            chat_completion(
                json!({
                    "role": "assistant",
                    "content": null,
                    "tool_calls": [{
                        "id": "call_1",
                        "type": "function",
                        "function": { "name": "get_weather", "arguments": "{\"city\":\"Seattle\"}" }
                    }]
                }),
                "tool_calls",
            ),
        ),
        (
            "application/json",
            chat_completion(
                json!({ "role": "assistant", "content": "It is 72F and sunny." }),
                "stop",
            ),
        ),
    ]);

    let result = turn_within_stack_budget(write_prompty("stack-tool-turn", &endpoint, false));
    assert_eq!(result, "It is 72F and sunny.");
}

#[test]
fn streaming_tool_turn_fits_stack_budget() {
    register();
    let endpoint = serve(vec![
        (
            "text/event-stream",
            sse(&[
                json!({"choices": [{"index": 0, "delta": {"role": "assistant", "tool_calls": [{
                    "index": 0, "id": "call_1", "type": "function",
                    "function": { "name": "get_weather", "arguments": "" }
                }]}}]}),
                json!({"choices": [{"index": 0, "delta": {"tool_calls": [{
                    "index": 0, "function": { "arguments": "{\"city\":\"Seattle\"}" }
                }]}}]}),
                json!({"choices": [{"index": 0, "delta": {}, "finish_reason": "tool_calls"}]}),
            ]),
        ),
        (
            "text/event-stream",
            sse(&[
                json!({"choices": [{"index": 0, "delta": {"role": "assistant", "content": "It is 72F"}}]}),
                json!({"choices": [{"index": 0, "delta": {"content": " and sunny."}}]}),
                json!({"choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}]}),
            ]),
        ),
    ]);

    let result = turn_within_stack_budget(write_prompty("stack-stream-turn", &endpoint, true));
    assert!(
        result.to_string().contains("sunny"),
        "unexpected streaming result: {result}"
    );
}

#[test]
fn public_turn_futures_stay_small() {
    let agent = prompty::Agent::default();
    let turn = prompty::turn(&agent, None, None);
    let from_path = prompty::turn_from_path("unused.prompty", None, None);
    let with_request = prompty::turn_with_engine_request(
        &agent,
        prompty::TurnEngineRequest::new("session", "turn", Vec::new()),
        None,
    );
    let sizes = [
        ("turn", std::mem::size_of_val(&turn)),
        ("turn_from_path", std::mem::size_of_val(&from_path)),
        (
            "turn_with_engine_request",
            std::mem::size_of_val(&with_request),
        ),
    ];
    for (name, size) in sizes {
        eprintln!("{name} future: {size} bytes");
        assert!(
            size <= MAX_TURN_FUTURE_BYTES,
            "{name} future is {size} bytes (limit {MAX_TURN_FUTURE_BYTES})"
        );
    }
}
