//! Wire format vector tests — validate against shared spec vectors.
//!
//! Reads the generated `vectors.json` (toRequest operation) and tests that our wire format
//! conversion matches the expected output for all Anthropic-provider vectors.

use prompty::model::Agent;
use prompty::model::context::LoadContext;
use prompty::types::{ContentPart, Message, Role};
use prompty_anthropic::wire;
use serde_json::{Value, json};

fn spec_root() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("..")
        .join("spec")
}

fn load_wire_vectors() -> Vec<Value> {
    let path = spec_root()
        .parent()
        .unwrap()
        .join("schema")
        .join("tsp-output")
        .join(".typra-generated")
        .join("vectors.json");
    let content = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("Failed to read vectors at {}: {e}", path.display()));
    let doc: Value = serde_json::from_str(&content).expect("Invalid JSON in vectors.json");
    doc["vectors"]
        .as_array()
        .expect("vectors.json must have a 'vectors' array")
        .iter()
        .filter(|e| e.get("operation").and_then(Value::as_str) == Some("toRequest"))
        .map(|e| e["vector"].clone())
        .collect()
}

fn load_process_vectors() -> Vec<Value> {
    let path = spec_root()
        .parent()
        .unwrap()
        .join("schema")
        .join("tsp-output")
        .join(".typra-generated")
        .join("vectors.json");
    let content = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("Failed to read vectors at {}: {e}", path.display()));
    let doc: Value = serde_json::from_str(&content).expect("Invalid JSON in vectors.json");
    doc["vectors"]
        .as_array()
        .expect("vectors.json must have a 'vectors' array")
        .iter()
        .filter(|e| e.get("operation").and_then(Value::as_str) == Some("process"))
        .map(|e| e["vector"].clone())
        .collect()
}

/// Build messages from vector input content/messages format.
fn build_messages(input: &Value) -> Vec<Message> {
    let msgs = input["messages"]
        .as_array()
        .expect("messages should be array");
    msgs.iter()
        .map(|m| {
            let role = Role::from_str_opt(m["role"].as_str().unwrap()).unwrap();
            let content = m["content"].as_array().expect("content should be array");
            let parts: Vec<ContentPart> = content
                .iter()
                .map(|p| {
                    let kind = p["kind"].as_str().unwrap();
                    match kind {
                        "text" => ContentPart::text(p["value"].as_str().unwrap()),
                        "image" => ContentPart::image(
                            p["value"].as_str().unwrap(),
                            None,
                            p.get("mediaType")
                                .and_then(|v| v.as_str())
                                .map(String::from),
                        ),
                        "audio" => ContentPart::audio(
                            p["value"].as_str().unwrap(),
                            p.get("mediaType")
                                .and_then(|v| v.as_str())
                                .map(String::from),
                        ),
                        _ => panic!("Unknown content kind: {kind}"),
                    }
                })
                .collect();
            Message {
                role,
                parts,
                ..Default::default()
            }
        })
        .collect()
}

/// Build a Prompty agent from vector input fields.
fn build_agent(input: &Value) -> Agent {
    let api_type = input
        .get("apiType")
        .and_then(|v| v.as_str())
        .unwrap_or("chat");
    let provider = input
        .get("agent")
        .and_then(|a| a.get("model"))
        .and_then(|m| m.get("provider"))
        .and_then(|v| v.as_str())
        .unwrap_or("anthropic");

    let mut data = json!({
        "name": "test",
        "kind": "prompt",
        "model": {
            "apiType": api_type,
            "provider": provider,
        },
        "instructions": "test",
    });

    // Spec §7.0: never inject a default model id; an absent `model_id` stays absent.
    if let Some(model_id) = input.get("model_id").and_then(Value::as_str) {
        data["model"]["id"] = json!(model_id);
    }

    if let Some(options) = input.get("options") {
        if options.is_object() && !options.as_object().unwrap().is_empty() {
            data["model"]["options"] = options.clone();
        }
    }

    if let Some(tools) = input.get("tools") {
        if tools.is_array() && !tools.as_array().unwrap().is_empty() {
            data["tools"] = tools.clone();
        }
    }

    if let Some(outputs) = input.get("outputs") {
        if outputs.is_array() && !outputs.as_array().unwrap().is_empty() {
            data["outputs"] = outputs.clone();
        }
    }

    Agent::load_from_value(&data, &LoadContext::default())
}

fn build_agent_for_process(input: &Value) -> Agent {
    let has_outputs = input
        .get("has_outputs")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let provider = input
        .get("agent")
        .and_then(|a| a.get("model"))
        .and_then(|m| m.get("provider"))
        .and_then(|v| v.as_str())
        .unwrap_or("anthropic");

    let mut data = json!({
        "name": "test",
        "kind": "prompt",
        "model": {"id": "claude-3", "provider": provider},
        "instructions": "test",
    });

    if has_outputs {
        data["outputs"] = json!([
            {"name": "result", "kind": "string"}
        ]);
    }

    Agent::load_from_value(&data, &LoadContext::default())
}

/// Compare two JSON values, ignoring key order in objects.
fn json_eq(actual: &Value, expected: &Value) -> bool {
    match (actual, expected) {
        (Value::Object(a), Value::Object(b)) => {
            if a.len() != b.len() {
                return false;
            }
            a.iter()
                .all(|(k, v)| b.get(k).is_some_and(|bv| json_eq(v, bv)))
        }
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(av, bv)| json_eq(av, bv))
        }
        _ => actual == expected,
    }
}

// ---------------------------------------------------------------------------
// Wire format vector tests
// ---------------------------------------------------------------------------

macro_rules! wire_test {
    ($name:ident) => {
        #[test]
        fn $name() {
            let vectors = load_wire_vectors();
            let test_name = stringify!($name);
            let vector = vectors
                .iter()
                .find(|v| v["name"].as_str() == Some(test_name))
                .unwrap_or_else(|| panic!("Vector '{test_name}' not found"));

            let input = &vector["input"];
            let provider = input
                .get("agent")
                .and_then(|a| a.get("model"))
                .and_then(|m| m.get("provider"))
                .and_then(|v| v.as_str())
                .unwrap_or("");

            // Skip non-Anthropic vectors
            if provider != "anthropic" {
                return;
            }

            let agent = build_agent(input);
            let messages = build_messages(input);
            let result = wire::build_chat_args(&agent, &messages);

            if let Some(expected_error) = vector.get("expectedError") {
                let error = result.expect_err(&format!("Vector '{test_name}' expected an error"));
                let error = error
                    .model_id_required()
                    .unwrap_or_else(|| panic!("Vector '{test_name}' unexpected error: {error}"));
                let observed = json!({
                    "kind": error.kind(),
                    "provider": error.provider,
                    "apiType": error.api_type,
                    "message": error.to_string(),
                });
                assert!(
                    json_eq(&observed, expected_error),
                    "Vector '{test_name}' error mismatch:\n  actual:   {observed}\n  expected: {expected_error}",
                );
                return;
            }

            let actual =
                result.unwrap_or_else(|error| panic!("Vector '{test_name}' schema error: {error}"));
            let expected = &vector["expected"]["request_body"];

            assert!(
                json_eq(&actual, expected),
                "Vector '{test_name}' mismatch:\n  actual:   {}\n  expected: {}",
                serde_json::to_string_pretty(&actual).unwrap(),
                serde_json::to_string_pretty(expected).unwrap(),
            );
        }
    };
}

wire_test!(anthropic_system_separate);
wire_test!(anthropic_max_tokens_required);
wire_test!(anthropic_image_format);
wire_test!(anthropic_tool_wire);
wire_test!(anthropic_options);
wire_test!(model_id_required_anthropic);

// ---------------------------------------------------------------------------
// Process vector tests
// ---------------------------------------------------------------------------

macro_rules! process_test {
    ($name:ident) => {
        #[test]
        fn $name() {
            let vectors = load_process_vectors();
            let test_name = stringify!($name);
            let vector = vectors
                .iter()
                .find(|v| v["name"].as_str() == Some(test_name))
                .unwrap_or_else(|| panic!("Process vector '{test_name}' not found"));

            let input = &vector["input"];
            let provider = input
                .get("agent")
                .and_then(|a| a.get("model"))
                .and_then(|m| m.get("provider"))
                .and_then(|v| v.as_str())
                .unwrap_or("");

            // Skip non-Anthropic vectors
            if provider != "anthropic" {
                return;
            }

            let agent = build_agent_for_process(input);
            let response = &input["response"];
            let actual =
                prompty_anthropic::process_response(&agent, response).expect("process failed");
            let expected = &vector["expected"]["result"];

            assert!(
                json_eq(&actual, expected),
                "Process vector '{test_name}' mismatch:\n  actual:   {}\n  expected: {}",
                serde_json::to_string_pretty(&actual).unwrap(),
                serde_json::to_string_pretty(expected).unwrap(),
            );
        }
    };
}

process_test!(anthropic_text);
process_test!(anthropic_tool_use);
process_test!(anthropic_multiple_text_blocks);
process_test!(anthropic_structured_output);
