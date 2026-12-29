//! Wire format vector tests — validate against shared spec vectors.
//!
//! Reads the generated `vectors.json` (toRequest operation) and tests that our wire format
//! conversion matches the expected output for all OpenAI-provider vectors.

use prompty::model::context::LoadContext;
use prompty::model::{Agent, Property, PropertyKind, ToolKind};
use prompty::types::{ContentPart, Message, Role};
use prompty_openai::wire;
use serde_json::{Value, json};

fn spec_root() -> std::path::PathBuf {
    // runtime/rust/ → project root → spec/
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
        .unwrap_or("openai");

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
            let mut tools = tools.clone();
            normalize_array_items(&mut tools);
            data["tools"] = tools;
        }
    }

    if let Some(outputs) = input.get("outputs") {
        if outputs.is_array() && !outputs.as_array().unwrap().is_empty() {
            data["outputs"] = outputs.clone();
        }
    }

    let mut agent = Agent::load_from_value(&data, &LoadContext::default());
    clear_synthetic_array_items(&mut agent);
    agent
}

fn normalize_array_items(value: &mut Value) {
    match value {
        Value::Object(map) => {
            if map.get("kind").and_then(Value::as_str) == Some("array")
                && !map.contains_key("items")
            {
                map.insert(
                    "items".to_string(),
                    json!({"kind": "__prompty_unspecified_array_item"}),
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
// Individual vector tests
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
                .unwrap_or("openai");

            // Foundry shares the OpenAI wire builders; skip other providers.
            if provider != "openai" && provider != "foundry" {
                return;
            }

            let agent = build_agent(input);
            let messages = build_messages(input);
            let api_type = input
                .get("apiType")
                .and_then(|v| v.as_str())
                .unwrap_or("chat");

            let result = match api_type {
                "chat" | "agent" => wire::build_chat_args(&agent, &messages),
                "responses" => wire::build_responses_args(&agent, &messages),
                "embedding" => wire::build_embedding_args(&agent, &messages),
                "image" => wire::build_image_args(&agent, &messages),
                _ => panic!("Unknown apiType: {api_type}"),
            };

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

            if let Some(expected_warnings) = vector["expected"].get("warnings") {
                let warnings: Vec<&str> = prompty::select_model_id(&agent, api_type)
                    .expect("model selection")
                    .warning
                    .into_iter()
                    .collect();
                assert_eq!(&json!(warnings), expected_warnings, "Vector '{test_name}' warnings");
            }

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

wire_test!(chat_simple);
wire_test!(chat_with_options);
wire_test!(chat_single_text_optimized);
wire_test!(chat_multipart_content);
wire_test!(chat_audio_part);
wire_test!(chat_audio_mp3);
wire_test!(tools_function_wire);
wire_test!(tools_strict_mode);
wire_test!(embedding_wire);
wire_test!(image_wire);
wire_test!(kind_to_json_type_mapping);
wire_test!(chat_image_part);
wire_test!(structured_output);
wire_test!(structured_output_nested_optional);
wire_test!(options_max_completion_tokens);
wire_test!(options_stop_sequences);
wire_test!(options_additional_properties);
wire_test!(tools_bindings_stripped);
wire_test!(tools_null_when_empty);
wire_test!(chat_image_base64);
wire_test!(responses_simple);
wire_test!(responses_with_tools);
wire_test!(responses_structured_output);
wire_test!(model_id_explicit_passthrough);
wire_test!(model_id_explicit_embedding_no_warning);
wire_test!(model_id_missing_embedding_deprecated);
wire_test!(model_id_required_chat);
wire_test!(model_id_required_agent);
wire_test!(model_id_required_responses);
wire_test!(model_id_required_image);
wire_test!(model_id_required_whitespace);
wire_test!(model_id_required_foundry);

fn function_parameters_schema(parameters: Value) -> Result<Value, wire::SchemaError> {
    let agent = Agent::load_from_value(
        &json!({
            "name": "set-row-visual-test",
            "kind": "prompt",
            "model": { "id": "gpt-4", "provider": "openai" },
            "instructions": "test",
            "tools": [{
                "name": "set_row_visual",
                "kind": "function",
                "strict": true,
                "parameters": parameters,
            }],
        }),
        &LoadContext::default(),
    );

    wire::build_chat_args(&agent, &[]).map(|request| {
        request
            .pointer("/tools/0/function/parameters")
            .cloned()
            .expect("function parameters schema")
    })
}

fn assert_no_empty_type(schema: &Value) {
    match schema {
        Value::Object(values) => {
            assert_ne!(
                values.get("type"),
                Some(&Value::String(String::new())),
                "schemas must not emit an empty JSON Schema type: {schema}"
            );
            for value in values.values() {
                assert_no_empty_type(value);
            }
        }
        Value::Array(values) => {
            for value in values {
                assert_no_empty_type(value);
            }
        }
        _ => {}
    }
}

#[test]
fn set_row_visual_schema_supports_nullable_unions_and_nested_optionality() {
    let schema = function_parameters_schema(json!([
        {
            "name": "row",
            "kind": "object",
            "required": true,
            "properties": [
                {
                    "name": "color",
                    "kind": "string",
                    "nullable": true,
                    "required": true
                },
                {
                    "name": "border",
                    "kind": "union",
                    "nullable": true,
                    "anyOf": [
                        { "kind": "string", "enumValues": ["thin"] },
                        { "kind": "string", "enumValues": ["thick"] }
                    ],
                    "required": false
                },
                {
                    "name": "fill",
                    "kind": "union",
                    "anyOf": [
                        { "kind": "string" },
                        {
                            "kind": "object",
                            "properties": [
                                { "name": "theme", "kind": "string", "required": true },
                                { "name": "tint", "kind": "float", "required": false }
                            ]
                        }
                    ],
                    "required": true
                }
            ]
        }
    ]))
    .expect("valid anyOf union schema");

    assert_eq!(schema["properties"]["row"]["type"], "object");
    assert_eq!(
        schema["properties"]["row"]["required"],
        json!(["color", "border", "fill"])
    );
    assert_eq!(
        schema["properties"]["row"]["properties"]["color"]["type"],
        json!(["string", "null"])
    );
    assert_eq!(
        schema["properties"]["row"]["properties"]["border"]["anyOf"][0]["type"],
        "string"
    );
    assert_eq!(
        schema["properties"]["row"]["properties"]["border"]["anyOf"][1]["type"],
        "string"
    );
    assert_eq!(
        schema["properties"]["row"]["properties"]["border"]["anyOf"][2],
        json!({ "type": "null" })
    );
    assert_eq!(
        schema["properties"]["row"]["properties"]["fill"]["anyOf"][0]["type"],
        "string"
    );
    assert_eq!(
        schema["properties"]["row"]["properties"]["fill"]["anyOf"][1]["type"],
        "object"
    );
    assert_eq!(
        schema["properties"]["row"]["properties"]["fill"]["anyOf"][1]["required"],
        json!(["theme", "tint"])
    );
    assert_no_empty_type(&schema);
}

#[test]
fn strict_openai_schemas_use_required_nullable_optionals_and_nullable_enums() {
    let schema = function_parameters_schema(json!([
        {
            "name": "choice",
            "kind": "string",
            "required": false,
            "nullable": true,
            "enumValues": ["yes", "no"]
        },
        {
            "name": "extension",
            "kind": "my-extension",
            "required": false,
            "nullable": true
        }
    ]))
    .expect("strict schema");

    assert_eq!(schema["required"], json!(["choice", "extension"]));
    assert_eq!(
        schema["properties"]["choice"]["type"],
        json!(["string", "null"])
    );
    assert_eq!(
        schema["properties"]["choice"]["enum"],
        json!(["yes", "no", null])
    );
    assert_eq!(schema["properties"]["extension"], json!({}));
}

#[test]
fn strict_openai_schemas_reject_one_of_unions() {
    let result = function_parameters_schema(json!([{
        "name": "invalid",
        "kind": "union",
        "oneOf": [{"kind": "string"}, {"kind": "integer"}]
    }]));

    assert!(
        result.is_err(),
        "oneOf must be rejected before sending to OpenAI"
    );
}

#[test]
fn openai_schemas_reject_malformed_unions_without_panicking() {
    for union in [
        json!({"name": "invalid", "kind": "union"}),
        json!({
            "name": "invalid",
            "kind": "union",
            "oneOf": [{"kind": "string"}],
            "anyOf": [{"kind": "integer"}]
        }),
    ] {
        assert!(
            function_parameters_schema(json!([union])).is_err(),
            "malformed unions must return an error"
        );
    }
}
