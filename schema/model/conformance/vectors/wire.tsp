import "@typra/emitter";

namespace Prompty.Conformance.Vectors;

// Behavior vectors migrated from spec/vectors/wire/wire_vectors.json — bound to WireMapper.toRequest.
// Authored as a JSON-STRING vector set (Typra 0.7.0+ affordance): a triple-quoted
// constant Typra parses into vector entries, so raw provider/agent payloads with
// keyword keys (e.g. "model") are first-class. @vector inputs are opaque (unknown),
// JSON-compared conformance evidence emitted into the cross-runtime vectors.json.
const WireVectors = """
  [
    {
      "name": "chat_simple",
      "description": "§7.1.7 — Two messages (system + user), no tools, no options. Minimal chat request.",
      "stage": "wire",
      "provider": "openai",
      "targetApi": "chat",
      "input": {
        "agent": { "model": { "provider": "openai" } },
        "apiType": "chat",
        "model_id": "gpt-4",
        "messages": [
          {
            "role": "system",
            "content": [
              {
                "kind": "text",
                "value": "Be helpful"
              }
            ]
          },
          {
            "role": "user",
            "content": [
              {
                "kind": "text",
                "value": "Hello"
              }
            ]
          }
        ],
        "tools": [],
        "options": {},
        "outputs": []
      },
      "expected": {
        "request_body": {
          "model": "gpt-4",
          "messages": [
            {
              "role": "system",
              "content": "Be helpful"
            },
            {
              "role": "user",
              "content": "Hello"
            }
          ]
        }
      }
    },
    {
      "name": "chat_with_options",
      "description": "§7.1.5 — All standard ModelOptions mapped to OpenAI parameter names.",
      "stage": "wire",
      "provider": "openai",
      "targetApi": "chat",
      "input": {
        "agent": { "model": { "provider": "openai" } },
        "apiType": "chat",
        "model_id": "gpt-4",
        "messages": [
          {
            "role": "user",
            "content": [
              {
                "kind": "text",
                "value": "Hello"
              }
            ]
          }
        ],
        "tools": [],
        "options": {
          "temperature": 0.5,
          "maxOutputTokens": 100,
          "topP": 0.9,
          "frequencyPenalty": 0.1,
          "presencePenalty": 0.2,
          "seed": 42,
          "stopSequences": [
            "END"
          ]
        },
        "outputs": []
      },
      "expected": {
        "request_body": {
          "model": "gpt-4",
          "messages": [
            {
              "role": "user",
              "content": "Hello"
            }
          ],
          "temperature": 0.5,
          "max_completion_tokens": 100,
          "top_p": 0.9,
          "frequency_penalty": 0.1,
          "presence_penalty": 0.2,
          "seed": 42,
          "stop": [
            "END"
          ]
        }
      }
    },
    {
      "name": "chat_single_text_optimized",
      "description": "§7.1.1 — Message with exactly 1 TextPart MUST produce a plain string content, not an array.",
      "stage": "wire",
      "provider": "openai",
      "targetApi": "chat",
      "input": {
        "agent": { "model": { "provider": "openai" } },
        "apiType": "chat",
        "model_id": "gpt-4",
        "messages": [
          {
            "role": "user",
            "content": [
              {
                "kind": "text",
                "value": "What is 2+2?"
              }
            ]
          }
        ],
        "tools": [],
        "options": {},
        "outputs": []
      },
      "expected": {
        "request_body": {
          "model": "gpt-4",
          "messages": [
            {
              "role": "user",
              "content": "What is 2+2?"
            }
          ]
        }
      }
    },
    {
      "name": "chat_multipart_content",
      "description": "§7.1.1/§7.1.2 — Message with TextPart + ImagePart MUST produce an array of typed content blocks.",
      "stage": "wire",
      "provider": "openai",
      "targetApi": "chat",
      "input": {
        "agent": { "model": { "provider": "openai" } },
        "apiType": "chat",
        "model_id": "gpt-4",
        "messages": [
          {
            "role": "user",
            "content": [
              {
                "kind": "text",
                "value": "Describe this image"
              },
              {
                "kind": "image",
                "value": "https://img.png"
              }
            ]
          }
        ],
        "tools": [],
        "options": {},
        "outputs": []
      },
      "expected": {
        "request_body": {
          "model": "gpt-4",
          "messages": [
            {
              "role": "user",
              "content": [
                {
                  "type": "text",
                  "text": "Describe this image"
                },
                {
                  "type": "image_url",
                  "image_url": {
                    "url": "https://img.png"
                  }
                }
              ]
            }
          ]
        }
      }
    },
    {
      "name": "chat_audio_part",
      "description": "§7.1.2 — AudioPart with mediaType audio/wav maps to input_audio with format 'wav'.",
      "stage": "wire",
      "provider": "openai",
      "targetApi": "chat",
      "input": {
        "agent": { "model": { "provider": "openai" } },
        "apiType": "chat",
        "model_id": "gpt-4",
        "messages": [
          {
            "role": "user",
            "content": [
              {
                "kind": "audio",
                "value": "YmFzZTY0ZGF0YQ==",
                "mediaType": "audio/wav"
              }
            ]
          }
        ],
        "tools": [],
        "options": {},
        "outputs": []
      },
      "expected": {
        "request_body": {
          "model": "gpt-4",
          "messages": [
            {
              "role": "user",
              "content": [
                {
                  "type": "input_audio",
                  "input_audio": {
                    "data": "YmFzZTY0ZGF0YQ==",
                    "format": "wav"
                  }
                }
              ]
            }
          ]
        }
      }
    },
    {
      "name": "chat_audio_mp3",
      "description": "§7.1.2 — AudioPart with mediaType audio/mpeg MUST map to format 'mp3', not 'mpeg'.",
      "stage": "wire",
      "provider": "openai",
      "targetApi": "chat",
      "input": {
        "agent": { "model": { "provider": "openai" } },
        "apiType": "chat",
        "model_id": "gpt-4",
        "messages": [
          {
            "role": "user",
            "content": [
              {
                "kind": "audio",
                "value": "YmFzZTY0ZGF0YQ==",
                "mediaType": "audio/mpeg"
              }
            ]
          }
        ],
        "tools": [],
        "options": {},
        "outputs": []
      },
      "expected": {
        "request_body": {
          "model": "gpt-4",
          "messages": [
            {
              "role": "user",
              "content": [
                {
                  "type": "input_audio",
                  "input_audio": {
                    "data": "YmFzZTY0ZGF0YQ==",
                    "format": "mp3"
                  }
                }
              ]
            }
          ]
        }
      }
    },
    {
      "name": "tools_function_wire",
      "description": "§7.1.3 — FunctionTool projected as OpenAI function definition with JSON Schema parameters.",
      "stage": "wire",
      "provider": "openai",
      "targetApi": "chat",
      "input": {
        "agent": { "model": { "provider": "openai" } },
        "apiType": "chat",
        "model_id": "gpt-4",
        "messages": [
          {
            "role": "user",
            "content": [
              {
                "kind": "text",
                "value": "What is the weather?"
              }
            ]
          }
        ],
        "tools": [
          {
            "kind": "function",
            "name": "get_weather",
            "description": "Get weather",
            "parameters": [
              {
                "name": "city",
                "kind": "string",
                "required": true
              }
            ]
          }
        ],
        "options": {},
        "outputs": []
      },
      "expected": {
        "request_body": {
          "model": "gpt-4",
          "messages": [
            {
              "role": "user",
              "content": "What is the weather?"
            }
          ],
          "tools": [
            {
              "type": "function",
              "function": {
                "name": "get_weather",
                "description": "Get weather",
                "parameters": {
                  "type": "object",
                  "properties": {
                    "city": {
                      "type": "string"
                    }
                  },
                  "required": [
                    "city"
                  ]
                }
              }
            }
          ]
        }
      }
    },
    {
      "name": "tools_strict_mode",
      "description": "§7.1.3 — FunctionTool with strict=true: strict lives on function def, additionalProperties=false in parameters schema.",
      "stage": "wire",
      "provider": "openai",
      "targetApi": "chat",
      "input": {
        "agent": { "model": { "provider": "openai" } },
        "apiType": "chat",
        "model_id": "gpt-4",
        "messages": [
          {
            "role": "user",
            "content": [
              {
                "kind": "text",
                "value": "Get the weather"
              }
            ]
          }
        ],
        "tools": [
          {
            "kind": "function",
            "name": "get_weather",
            "description": "Get weather",
            "strict": true,
            "parameters": [
              {
                "name": "city",
                "kind": "string",
                "required": true
              }
            ]
          }
        ],
        "options": {},
        "outputs": []
      },
      "expected": {
        "request_body": {
          "model": "gpt-4",
          "messages": [
            {
              "role": "user",
              "content": "Get the weather"
            }
          ],
          "tools": [
            {
              "type": "function",
              "function": {
                "name": "get_weather",
                "description": "Get weather",
                "strict": true,
                "parameters": {
                  "type": "object",
                  "properties": {
                    "city": {
                      "type": "string"
                    }
                  },
                  "required": [
                    "city"
                  ],
                  "additionalProperties": false
                }
              }
            }
          ]
        }
      }
    },
    {
      "name": "tools_bindings_stripped",
      "description": "§7.1.3 — Parameters listed in bindings MUST be stripped from wire tools (properties AND required).",
      "stage": "wire",
      "provider": "openai",
      "targetApi": "chat",
      "input": {
        "agent": { "model": { "provider": "openai" } },
        "apiType": "chat",
        "model_id": "gpt-4",
        "messages": [
          {
            "role": "user",
            "content": [
              {
                "kind": "text",
                "value": "Get the weather"
              }
            ]
          }
        ],
        "tools": [
          {
            "kind": "function",
            "name": "get_weather",
            "description": "Get weather",
            "parameters": [
              {
                "name": "location",
                "kind": "string",
                "required": true
              },
              {
                "name": "unit",
                "kind": "string",
                "required": true
              }
            ],
            "bindings": {
              "unit": {
                "input": "preferred_unit"
              }
            }
          }
        ],
        "options": {},
        "outputs": []
      },
      "expected": {
        "request_body": {
          "model": "gpt-4",
          "messages": [
            {
              "role": "user",
              "content": "Get the weather"
            }
          ],
          "tools": [
            {
              "type": "function",
              "function": {
                "name": "get_weather",
                "description": "Get weather",
                "parameters": {
                  "type": "object",
                  "properties": {
                    "location": {
                      "type": "string"
                    }
                  },
                  "required": [
                    "location"
                  ]
                }
              }
            }
          ]
        }
      }
    },
    {
      "name": "tools_null_when_empty",
      "description": "§7.1.3 — When no tools are defined, the tools key MUST be absent from the request entirely.",
      "stage": "wire",
      "provider": "openai",
      "targetApi": "chat",
      "input": {
        "agent": { "model": { "provider": "openai" } },
        "apiType": "chat",
        "model_id": "gpt-4",
        "messages": [
          {
            "role": "user",
            "content": [
              {
                "kind": "text",
                "value": "Hello"
              }
            ]
          }
        ],
        "tools": [],
        "options": {},
        "outputs": []
      },
      "expected": {
        "request_body": {
          "model": "gpt-4",
          "messages": [
            {
              "role": "user",
              "content": "Hello"
            }
          ]
        }
      }
    },
    {
      "name": "structured_output",
      "description": "§7.1.6 — outputs converted to response_format with json_schema, strict=true, additionalProperties=false.",
      "stage": "wire",
      "provider": "openai",
      "targetApi": "chat",
      "input": {
        "agent": { "model": { "provider": "openai" } },
        "apiType": "chat",
        "model_id": "gpt-4",
        "messages": [
          {
            "role": "user",
            "content": [
              {
                "kind": "text",
                "value": "What is the weather in Paris?"
              }
            ]
          }
        ],
        "tools": [],
        "options": {},
        "outputs": [
          {
            "name": "city",
            "kind": "string",
            "required": true
          },
          {
            "name": "temp",
            "kind": "integer",
            "required": true
          }
        ]
      },
      "expected": {
        "request_body": {
          "model": "gpt-4",
          "messages": [
            {
              "role": "user",
              "content": "What is the weather in Paris?"
            }
          ],
          "response_format": {
            "type": "json_schema",
            "json_schema": {
              "name": "structured_output",
              "strict": true,
              "schema": {
                "type": "object",
                "properties": {
                  "city": {
                    "type": "string"
                  },
                  "temp": {
                    "type": "integer"
                  }
                },
                "required": [
                  "city",
                  "temp"
                ],
                "additionalProperties": false
              }
            }
          }
        }
      }
    },
    {
      "name": "structured_output_nested_optional",
      "description": "§7.1.4/§7.1.6 — OpenAI strict mode recursively requires every object property and represents optional fields as nullable.",
      "stage": "wire",
      "provider": "openai",
      "targetApi": "chat",
      "input": {
        "agent": { "model": { "provider": "openai" } },
        "apiType": "chat",
        "model_id": "gpt-4o-mini",
        "messages": [
          {
            "role": "user",
            "content": [
              {
                "kind": "text",
                "value": "Choose a visual style."
              }
            ]
          }
        ],
        "tools": [],
        "options": {},
        "outputs": [
          {
            "name": "style",
            "kind": "object",
            "required": true,
            "properties": [
              {
                "name": "color",
                "kind": "string",
                "required": true
              },
              {
                "name": "border",
                "kind": "string",
                "required": false
              }
            ]
          }
        ]
      },
      "expected": {
        "request_body": {
          "model": "gpt-4o-mini",
          "messages": [
            {
              "role": "user",
              "content": "Choose a visual style."
            }
          ],
          "response_format": {
            "type": "json_schema",
            "json_schema": {
              "name": "structured_output",
              "strict": true,
              "schema": {
                "type": "object",
                "properties": {
                  "style": {
                    "type": "object",
                    "properties": {
                      "color": {
                        "type": "string"
                      },
                      "border": {
                        "type": [
                          "string",
                          "null"
                        ]
                      }
                    },
                    "required": [
                      "color",
                      "border"
                    ],
                    "additionalProperties": false
                  }
                },
                "required": [
                  "style"
                ],
                "additionalProperties": false
              }
            }
          }
        }
      }
    },
    {
      "name": "kind_to_json_type_mapping",
      "description": "§7.1.4 — All Property kind values mapped to JSON Schema types: string→string, integer→integer, float→number, boolean→boolean, array→array, object→object.",
      "stage": "wire",
      "provider": "openai",
      "targetApi": "chat",
      "input": {
        "agent": { "model": { "provider": "openai" } },
        "apiType": "chat",
        "model_id": "gpt-4",
        "messages": [
          {
            "role": "user",
            "content": [
              {
                "kind": "text",
                "value": "Test"
              }
            ]
          }
        ],
        "tools": [
          {
            "kind": "function",
            "name": "test_types",
            "description": "Tests all type mappings",
            "parameters": [
              {
                "name": "a_string",
                "kind": "string"
              },
              {
                "name": "an_integer",
                "kind": "integer"
              },
              {
                "name": "a_float",
                "kind": "float"
              },
              {
                "name": "a_boolean",
                "kind": "boolean"
              },
              {
                "name": "an_array",
                "kind": "array",
                "items": {
                  "kind": "string"
                }
              },
              {
                "name": "an_object",
                "kind": "object"
              }
            ]
          }
        ],
        "options": {},
        "outputs": []
      },
      "expected": {
        "request_body": {
          "model": "gpt-4",
          "messages": [
            {
              "role": "user",
              "content": "Test"
            }
          ],
          "tools": [
            {
              "type": "function",
              "function": {
                "name": "test_types",
                "description": "Tests all type mappings",
                "parameters": {
                  "type": "object",
                  "properties": {
                    "a_string": {
                      "type": "string"
                    },
                    "an_integer": {
                      "type": "integer"
                    },
                    "a_float": {
                      "type": "number"
                    },
                    "a_boolean": {
                      "type": "boolean"
                    },
                    "an_array": {
                      "type": "array",
                      "items": {
                        "type": "string"
                      }
                    },
                    "an_object": {
                      "type": "object"
                    }
                  }
                }
              }
            }
          ]
        }
      }
    },
    {
      "name": "embedding_wire",
      "description": "§7.2 — Embedding request: text extracted from messages, single string input (not array).",
      "stage": "wire",
      "provider": "openai",
      "targetApi": "embedding",
      "input": {
        "agent": { "model": { "provider": "openai" } },
        "apiType": "embedding",
        "model_id": "text-embedding-3-small",
        "messages": [
          {
            "role": "user",
            "content": [
              {
                "kind": "text",
                "value": "Hello world"
              }
            ]
          }
        ],
        "tools": [],
        "options": {},
        "outputs": []
      },
      "expected": {
        "request_body": {
          "model": "text-embedding-3-small",
          "input": "Hello world"
        }
      }
    },
    {
      "name": "image_wire",
      "description": "§7.3 — Image generation request: prompt extracted from last user message.",
      "stage": "wire",
      "provider": "openai",
      "targetApi": "image",
      "input": {
        "agent": { "model": { "provider": "openai" } },
        "apiType": "image",
        "model_id": "dall-e-3",
        "messages": [
          {
            "role": "user",
            "content": [
              {
                "kind": "text",
                "value": "A cat"
              }
            ]
          }
        ],
        "tools": [],
        "options": {},
        "outputs": []
      },
      "expected": {
        "request_body": {
          "model": "dall-e-3",
          "prompt": "A cat"
        }
      }
    },
    {
      "name": "model_id_required_chat",
      "description": "§7.0 — model.id omitted for chat: request building MUST fail with model_id_required naming the provider and apiType; no default model is substituted.",
      "stage": "wire",
      "provider": "openai",
      "targetApi": "chat",
      "input": {
        "agent": {
          "model": {
            "provider": "openai"
          }
        },
        "apiType": "chat",
        "messages": [
          {
            "role": "system",
            "content": [
              {
                "kind": "text",
                "value": "Be helpful"
              }
            ]
          },
          {
            "role": "user",
            "content": [
              {
                "kind": "text",
                "value": "Hello"
              }
            ]
          }
        ],
        "tools": [],
        "options": {},
        "outputs": []
      },
      "expectedError": {
        "kind": "model_id_required",
        "provider": "openai",
        "apiType": "chat",
        "message": "model.id is required for provider 'openai' apiType 'chat'. Set model.id in the .prompty frontmatter (for Azure OpenAI / Foundry, set it to the deployment name)."
      }
    },
    {
      "name": "model_id_required_agent",
      "description": "§7.0 — model.id omitted for apiType agent: MUST fail with model_id_required reporting apiType 'agent' (agent uses the chat wire format).",
      "stage": "wire",
      "provider": "openai",
      "targetApi": "agent",
      "input": {
        "agent": {
          "model": {
            "provider": "openai"
          }
        },
        "apiType": "agent",
        "messages": [
          {
            "role": "system",
            "content": [
              {
                "kind": "text",
                "value": "Be helpful"
              }
            ]
          },
          {
            "role": "user",
            "content": [
              {
                "kind": "text",
                "value": "Hello"
              }
            ]
          }
        ],
        "tools": [],
        "options": {},
        "outputs": []
      },
      "expectedError": {
        "kind": "model_id_required",
        "provider": "openai",
        "apiType": "agent",
        "message": "model.id is required for provider 'openai' apiType 'agent'. Set model.id in the .prompty frontmatter (for Azure OpenAI / Foundry, set it to the deployment name)."
      }
    },
    {
      "name": "model_id_required_responses",
      "description": "§7.0 — model.id omitted for responses: MUST fail with model_id_required.",
      "stage": "wire",
      "provider": "openai",
      "targetApi": "responses",
      "input": {
        "agent": {
          "model": {
            "provider": "openai"
          }
        },
        "apiType": "responses",
        "messages": [
          {
            "role": "system",
            "content": [
              {
                "kind": "text",
                "value": "Be helpful"
              }
            ]
          },
          {
            "role": "user",
            "content": [
              {
                "kind": "text",
                "value": "Hello"
              }
            ]
          }
        ],
        "tools": [],
        "options": {},
        "outputs": []
      },
      "expectedError": {
        "kind": "model_id_required",
        "provider": "openai",
        "apiType": "responses",
        "message": "model.id is required for provider 'openai' apiType 'responses'. Set model.id in the .prompty frontmatter (for Azure OpenAI / Foundry, set it to the deployment name)."
      }
    },
    {
      "name": "model_id_required_image",
      "description": "§7.0 — model.id omitted for image: MUST fail with model_id_required; no default image model.",
      "stage": "wire",
      "provider": "openai",
      "targetApi": "image",
      "input": {
        "agent": {
          "model": {
            "provider": "openai"
          }
        },
        "apiType": "image",
        "messages": [
          {
            "role": "user",
            "content": [
              {
                "kind": "text",
                "value": "A cat"
              }
            ]
          }
        ],
        "tools": [],
        "options": {},
        "outputs": []
      },
      "expectedError": {
        "kind": "model_id_required",
        "provider": "openai",
        "apiType": "image",
        "message": "model.id is required for provider 'openai' apiType 'image'. Set model.id in the .prompty frontmatter (for Azure OpenAI / Foundry, set it to the deployment name)."
      }
    },
    {
      "name": "model_id_required_whitespace",
      "description": "§7.0 — a whitespace-only model.id is treated as missing and MUST fail with model_id_required.",
      "stage": "wire",
      "provider": "openai",
      "targetApi": "chat",
      "input": {
        "agent": {
          "model": {
            "provider": "openai"
          }
        },
        "apiType": "chat",
        "model_id": "   ",
        "messages": [
          {
            "role": "system",
            "content": [
              {
                "kind": "text",
                "value": "Be helpful"
              }
            ]
          },
          {
            "role": "user",
            "content": [
              {
                "kind": "text",
                "value": "Hello"
              }
            ]
          }
        ],
        "tools": [],
        "options": {},
        "outputs": []
      },
      "expectedError": {
        "kind": "model_id_required",
        "provider": "openai",
        "apiType": "chat",
        "message": "model.id is required for provider 'openai' apiType 'chat'. Set model.id in the .prompty frontmatter (for Azure OpenAI / Foundry, set it to the deployment name)."
      }
    },
    {
      "name": "model_id_required_anthropic",
      "description": "§7.0 — Anthropic provider, model.id omitted: MUST fail with model_id_required; no default Claude model.",
      "stage": "wire",
      "provider": "anthropic",
      "targetApi": "chat",
      "input": {
        "agent": {
          "model": {
            "provider": "anthropic"
          }
        },
        "apiType": "chat",
        "messages": [
          {
            "role": "system",
            "content": [
              {
                "kind": "text",
                "value": "Be helpful"
              }
            ]
          },
          {
            "role": "user",
            "content": [
              {
                "kind": "text",
                "value": "Hello"
              }
            ]
          }
        ],
        "tools": [],
        "options": {},
        "outputs": []
      },
      "expectedError": {
        "kind": "model_id_required",
        "provider": "anthropic",
        "apiType": "chat",
        "message": "model.id is required for provider 'anthropic' apiType 'chat'. Set model.id in the .prompty frontmatter (for Azure OpenAI / Foundry, set it to the deployment name)."
      }
    },
    {
      "name": "model_id_required_foundry",
      "description": "§7.0 — Foundry / Azure OpenAI provider, model.id (deployment name) omitted: MUST fail with model_id_required, including for embeddings; no environment-variable fallback.",
      "stage": "wire",
      "provider": "foundry",
      "targetApi": "embedding",
      "input": {
        "agent": {
          "model": {
            "provider": "foundry"
          }
        },
        "apiType": "embedding",
        "messages": [
          {
            "role": "user",
            "content": [
              {
                "kind": "text",
                "value": "Hello world"
              }
            ]
          }
        ],
        "tools": [],
        "options": {},
        "outputs": []
      },
      "expectedError": {
        "kind": "model_id_required",
        "provider": "foundry",
        "apiType": "embedding",
        "message": "model.id is required for provider 'foundry' apiType 'embedding'. Set model.id in the .prompty frontmatter (for Azure OpenAI / Foundry, set it to the deployment name)."
      }
    },
    {
      "name": "model_id_required_embedding",
      "description": "§7.0 — OpenAI provider, model.id omitted for embedding: MUST fail with model_id_required like every other apiType; no default embedding model.",
      "stage": "wire",
      "provider": "openai",
      "targetApi": "embedding",
      "input": {
        "agent": {
          "model": {
            "provider": "openai"
          }
        },
        "apiType": "embedding",
        "messages": [
          {
            "role": "user",
            "content": [
              {
                "kind": "text",
                "value": "Hello world"
              }
            ]
          }
        ],
        "tools": [],
        "options": {},
        "outputs": []
      },
      "expectedError": {
        "kind": "model_id_required",
        "provider": "openai",
        "apiType": "embedding",
        "message": "model.id is required for provider 'openai' apiType 'embedding'. Set model.id in the .prompty frontmatter (for Azure OpenAI / Foundry, set it to the deployment name)."
      }
    },
    {
      "name": "model_id_explicit_embedding",
      "description": "§7.0 — explicit model.id for embedding is sent verbatim.",
      "stage": "wire",
      "provider": "openai",
      "targetApi": "embedding",
      "input": {
        "agent": {
          "model": {
            "provider": "openai"
          }
        },
        "apiType": "embedding",
        "model_id": "my-embedding-deployment",
        "messages": [
          {
            "role": "user",
            "content": [
              {
                "kind": "text",
                "value": "Hello world"
              }
            ]
          }
        ],
        "tools": [],
        "options": {},
        "outputs": []
      },
      "expected": {
        "request_body": {
          "model": "my-embedding-deployment",
          "input": "Hello world"
        }
      }
    },
    {
      "name": "model_id_explicit_passthrough",
      "description": "§7.0 — an explicit model.id (any deployment name) is sent verbatim.",
      "stage": "wire",
      "provider": "openai",
      "targetApi": "chat",
      "input": {
        "agent": {
          "model": {
            "provider": "openai"
          }
        },
        "apiType": "chat",
        "model_id": "my-deployment",
        "messages": [
          {
            "role": "system",
            "content": [
              {
                "kind": "text",
                "value": "Be helpful"
              }
            ]
          },
          {
            "role": "user",
            "content": [
              {
                "kind": "text",
                "value": "Hello"
              }
            ]
          }
        ],
        "tools": [],
        "options": {},
        "outputs": []
      },
      "expected": {
        "request_body": {
          "model": "my-deployment",
          "messages": [
            {
              "role": "system",
              "content": "Be helpful"
            },
            {
              "role": "user",
              "content": "Hello"
            }
          ]
        }
      }
    },
    {
      "name": "reasoning_passthrough_chat_deployment",
      "description": "§7.1.5 — reasoningEffort and sampling options are sent as written for an arbitrary deployment name; runtimes MUST NOT strip options using model-name heuristics.",
      "stage": "wire",
      "provider": "openai",
      "targetApi": "chat",
      "input": {
        "agent": {
          "model": {
            "provider": "openai"
          }
        },
        "apiType": "chat",
        "model_id": "my-deployment",
        "messages": [
          {
            "role": "user",
            "content": [
              {
                "kind": "text",
                "value": "Hello"
              }
            ]
          }
        ],
        "tools": [],
        "options": {
          "temperature": 0.2,
          "reasoningEffort": "high"
        },
        "outputs": []
      },
      "expected": {
        "request_body": {
          "model": "my-deployment",
          "messages": [
            {
              "role": "user",
              "content": "Hello"
            }
          ],
          "temperature": 0.2,
          "reasoning_effort": "high"
        }
      }
    },
    {
      "name": "reasoning_passthrough_chat_reasoning_model",
      "description": "§7.1.5 — on a recognized reasoning-model name, user-set sampling options (temperature) are still sent as written alongside reasoning_effort; the provider is authoritative.",
      "stage": "wire",
      "provider": "openai",
      "targetApi": "chat",
      "input": {
        "agent": {
          "model": {
            "provider": "openai"
          }
        },
        "apiType": "chat",
        "model_id": "gpt-6.2-sol",
        "messages": [
          {
            "role": "user",
            "content": [
              {
                "kind": "text",
                "value": "Hello"
              }
            ]
          }
        ],
        "tools": [],
        "options": {
          "temperature": 0.2,
          "reasoningEffort": "low"
        },
        "outputs": []
      },
      "expected": {
        "request_body": {
          "model": "gpt-6.2-sol",
          "messages": [
            {
              "role": "user",
              "content": "Hello"
            }
          ],
          "temperature": 0.2,
          "reasoning_effort": "low"
        }
      }
    },
    {
      "name": "reasoning_passthrough_responses_deployment",
      "description": "§7.4.2 — Responses: reasoningEffort on an arbitrary deployment name nests as reasoning.effort and is never stripped; temperature is sent as written.",
      "stage": "wire",
      "provider": "openai",
      "targetApi": "responses",
      "input": {
        "agent": {
          "model": {
            "provider": "openai"
          }
        },
        "apiType": "responses",
        "model_id": "my-deployment",
        "messages": [
          {
            "role": "user",
            "content": [
              {
                "kind": "text",
                "value": "Hello"
              }
            ]
          }
        ],
        "tools": [],
        "options": {
          "temperature": 0.2,
          "reasoningEffort": "medium"
        },
        "outputs": []
      },
      "expected": {
        "request_body": {
          "model": "my-deployment",
          "input": [
            {
              "role": "user",
              "content": "Hello"
            }
          ],
          "temperature": 0.2,
          "reasoning": {
            "effort": "medium"
          }
        }
      }
    },
    {
      "name": "options_max_completion_tokens",
      "description": "§7.1.5 — maxOutputTokens MUST map to max_completion_tokens, NOT the deprecated max_tokens.",
      "stage": "wire",
      "provider": "openai",
      "targetApi": "chat",
      "input": {
        "agent": { "model": { "provider": "openai" } },
        "apiType": "chat",
        "model_id": "gpt-4",
        "messages": [
          {
            "role": "user",
            "content": [
              {
                "kind": "text",
                "value": "Hello"
              }
            ]
          }
        ],
        "tools": [],
        "options": {
          "maxOutputTokens": 500
        },
        "outputs": []
      },
      "expected": {
        "request_body": {
          "model": "gpt-4",
          "messages": [
            {
              "role": "user",
              "content": "Hello"
            }
          ],
          "max_completion_tokens": 500
        }
      }
    },
    {
      "name": "options_stop_sequences",
      "description": "§7.1.5 — stopSequences MUST map to 'stop' in the OpenAI wire format.",
      "stage": "wire",
      "provider": "openai",
      "targetApi": "chat",
      "input": {
        "agent": { "model": { "provider": "openai" } },
        "apiType": "chat",
        "model_id": "gpt-4",
        "messages": [
          {
            "role": "user",
            "content": [
              {
                "kind": "text",
                "value": "Hello"
              }
            ]
          }
        ],
        "tools": [],
        "options": {
          "stopSequences": [
            ".",
            "!"
          ]
        },
        "outputs": []
      },
      "expected": {
        "request_body": {
          "model": "gpt-4",
          "messages": [
            {
              "role": "user",
              "content": "Hello"
            }
          ],
          "stop": [
            ".",
            "!"
          ]
        }
      }
    },
    {
      "name": "options_additional_properties",
      "description": "§7.1.5 — additionalProperties from ModelOptions MUST be merged into the request as top-level keys.",
      "stage": "wire",
      "provider": "openai",
      "targetApi": "chat",
      "input": {
        "agent": { "model": { "provider": "openai" } },
        "apiType": "chat",
        "model_id": "gpt-4",
        "messages": [
          {
            "role": "user",
            "content": [
              {
                "kind": "text",
                "value": "Hello"
              }
            ]
          }
        ],
        "tools": [],
        "options": {
          "additionalProperties": {
            "logprobs": true
          }
        },
        "outputs": []
      },
      "expected": {
        "request_body": {
          "model": "gpt-4",
          "messages": [
            {
              "role": "user",
              "content": "Hello"
            }
          ],
          "logprobs": true
        }
      }
    },
    {
      "name": "anthropic_system_separate",
      "description": "§7.5 — Anthropic: system message extracted to top-level 'system' field; messages array contains only non-system messages.",
      "stage": "wire",
      "provider": "anthropic",
      "targetApi": "chat",
      "input": {
        "agent": { "model": { "provider": "anthropic" } },
        "apiType": "chat",
        "model_id": "claude-3",
        "messages": [
          {
            "role": "system",
            "content": [
              {
                "kind": "text",
                "value": "Be helpful"
              }
            ]
          },
          {
            "role": "user",
            "content": [
              {
                "kind": "text",
                "value": "Hello"
              }
            ]
          }
        ],
        "tools": [],
        "options": {
          "maxOutputTokens": 4096
        },
        "outputs": []
      },
      "expected": {
        "request_body": {
          "model": "claude-3",
          "system": "Be helpful",
          "messages": [
            {
              "role": "user",
              "content": [
                {
                  "type": "text",
                  "text": "Hello"
                }
              ]
            }
          ],
          "max_tokens": 4096
        }
      }
    },
    {
      "name": "anthropic_max_tokens_required",
      "description": "§7.5 — Anthropic: when maxOutputTokens is not set, max_tokens MUST default to 4096 (required by API).",
      "stage": "wire",
      "provider": "anthropic",
      "targetApi": "chat",
      "input": {
        "agent": { "model": { "provider": "anthropic" } },
        "apiType": "chat",
        "model_id": "claude-3",
        "messages": [
          {
            "role": "user",
            "content": [
              {
                "kind": "text",
                "value": "Hello"
              }
            ]
          }
        ],
        "tools": [],
        "options": {},
        "outputs": []
      },
      "expected": {
        "request_body": {
          "model": "claude-3",
          "messages": [
            {
              "role": "user",
              "content": [
                {
                  "type": "text",
                  "text": "Hello"
                }
              ]
            }
          ],
          "max_tokens": 4096
        }
      }
    },
    {
      "name": "anthropic_image_format",
      "description": "§7.5 — Anthropic: ImagePart uses base64 source block with media_type, not image_url format.",
      "stage": "wire",
      "provider": "anthropic",
      "targetApi": "chat",
      "input": {
        "agent": { "model": { "provider": "anthropic" } },
        "apiType": "chat",
        "model_id": "claude-3",
        "messages": [
          {
            "role": "user",
            "content": [
              {
                "kind": "text",
                "value": "Describe this image"
              },
              {
                "kind": "image",
                "value": "base64data",
                "mediaType": "image/png"
              }
            ]
          }
        ],
        "tools": [],
        "options": {
          "maxOutputTokens": 4096
        },
        "outputs": []
      },
      "expected": {
        "request_body": {
          "model": "claude-3",
          "messages": [
            {
              "role": "user",
              "content": [
                {
                  "type": "text",
                  "text": "Describe this image"
                },
                {
                  "type": "image",
                  "source": {
                    "type": "base64",
                    "media_type": "image/png",
                    "data": "base64data"
                  }
                }
              ]
            }
          ],
          "max_tokens": 4096
        }
      }
    },
    {
      "name": "chat_image_part",
      "description": "Image content part converted to OpenAI image_url format",
      "stage": "wire",
      "provider": "openai",
      "targetApi": "chat",
      "input": {
        "agent": { "model": { "provider": "openai" } },
        "apiType": "chat",
        "model_id": "gpt-4o",
        "messages": [
          {
            "role": "user",
            "content": [
              {
                "kind": "text",
                "value": "What's in this image?"
              },
              {
                "kind": "image",
                "value": "https://example.com/photo.jpg"
              }
            ]
          }
        ],
        "tools": [],
        "options": {},
        "outputs": []
      },
      "expected": {
        "request_body": {
          "model": "gpt-4o",
          "messages": [
            {
              "role": "user",
              "content": [
                {
                  "type": "text",
                  "text": "What's in this image?"
                },
                {
                  "type": "image_url",
                  "image_url": {
                    "url": "https://example.com/photo.jpg"
                  }
                }
              ]
            }
          ]
        }
      }
    },
    {
      "name": "chat_image_base64",
      "description": "Base64 data URI image part preserved as-is in image_url",
      "stage": "wire",
      "provider": "openai",
      "targetApi": "chat",
      "input": {
        "agent": { "model": { "provider": "openai" } },
        "apiType": "chat",
        "model_id": "gpt-4o",
        "messages": [
          {
            "role": "user",
            "content": [
              {
                "kind": "text",
                "value": "Describe this"
              },
              {
                "kind": "image",
                "value": "data:image/png;base64,iVBOR..."
              }
            ]
          }
        ],
        "tools": [],
        "options": {},
        "outputs": []
      },
      "expected": {
        "request_body": {
          "model": "gpt-4o",
          "messages": [
            {
              "role": "user",
              "content": [
                {
                  "type": "text",
                  "text": "Describe this"
                },
                {
                  "type": "image_url",
                  "image_url": {
                    "url": "data:image/png;base64,iVBOR..."
                  }
                }
              ]
            }
          ]
        }
      }
    },
    {
      "name": "responses_simple",
      "description": "Responses API: system becomes instructions, messages become input items",
      "stage": "wire",
      "provider": "openai",
      "targetApi": "responses",
      "input": {
        "agent": { "model": { "provider": "openai" } },
        "apiType": "responses",
        "model_id": "gpt-4o",
        "messages": [
          {
            "role": "system",
            "content": [
              {
                "kind": "text",
                "value": "Be helpful"
              }
            ]
          },
          {
            "role": "user",
            "content": [
              {
                "kind": "text",
                "value": "Hello"
              }
            ]
          }
        ],
        "tools": [],
        "options": {},
        "outputs": []
      },
      "expected": {
        "request_body": {
          "model": "gpt-4o",
          "instructions": "Be helpful",
          "input": [
            {
              "role": "user",
              "content": "Hello"
            }
          ]
        }
      }
    },
    {
      "name": "responses_with_tools",
      "description": "Responses API: tools use flat format (no nested function key)",
      "stage": "wire",
      "provider": "openai",
      "targetApi": "responses",
      "input": {
        "agent": { "model": { "provider": "openai" } },
        "apiType": "responses",
        "model_id": "gpt-4o",
        "messages": [
          {
            "role": "user",
            "content": [
              {
                "kind": "text",
                "value": "Weather?"
              }
            ]
          }
        ],
        "tools": [
          {
            "name": "get_weather",
            "kind": "function",
            "description": "Get weather",
            "parameters": [
              {
                "name": "city",
                "kind": "string",
                "required": true
              }
            ]
          }
        ],
        "options": {},
        "outputs": []
      },
      "expected": {
        "request_body": {
          "model": "gpt-4o",
          "input": [
            {
              "role": "user",
              "content": "Weather?"
            }
          ],
          "tools": [
            {
              "type": "function",
              "name": "get_weather",
              "description": "Get weather",
              "parameters": {
                "type": "object",
                "properties": {
                  "city": {
                    "type": "string"
                  }
                },
                "required": [
                  "city"
                ]
              }
            }
          ]
        }
      }
    },
    {
      "name": "anthropic_tool_wire",
      "description": "Anthropic: tools use input_schema (not parameters), name at top level",
      "stage": "wire",
      "provider": "anthropic",
      "targetApi": "chat",
      "input": {
        "agent": { "model": { "provider": "anthropic" } },
        "apiType": "chat",
        "model_id": "claude-sonnet-4-20250514",
        "messages": [
          {
            "role": "user",
            "content": [
              {
                "kind": "text",
                "value": "Weather?"
              }
            ]
          }
        ],
        "tools": [
          {
            "name": "get_weather",
            "kind": "function",
            "description": "Get weather",
            "parameters": [
              {
                "name": "city",
                "kind": "string",
                "required": true
              }
            ]
          }
        ],
        "options": {},
        "outputs": []
      },
      "expected": {
        "request_body": {
          "model": "claude-sonnet-4-20250514",
          "messages": [
            {
              "role": "user",
              "content": [
                {
                  "type": "text",
                  "text": "Weather?"
                }
              ]
            }
          ],
          "tools": [
            {
              "name": "get_weather",
              "description": "Get weather",
              "input_schema": {
                "type": "object",
                "properties": {
                  "city": {
                    "type": "string"
                  }
                },
                "required": [
                  "city"
                ]
              }
            }
          ],
          "max_tokens": 4096
        }
      }
    },
    {
      "name": "anthropic_options",
      "description": "Anthropic: option names map correctly (topK, stopSequences)",
      "stage": "wire",
      "provider": "anthropic",
      "targetApi": "chat",
      "input": {
        "agent": { "model": { "provider": "anthropic" } },
        "apiType": "chat",
        "model_id": "claude-sonnet-4-20250514",
        "messages": [
          {
            "role": "user",
            "content": [
              {
                "kind": "text",
                "value": "Hi"
              }
            ]
          }
        ],
        "tools": [],
        "options": {
          "temperature": 0.5,
          "topP": 0.9,
          "topK": 40,
          "maxOutputTokens": 2000,
          "stopSequences": [
            "END"
          ]
        },
        "outputs": []
      },
      "expected": {
        "request_body": {
          "model": "claude-sonnet-4-20250514",
          "messages": [
            {
              "role": "user",
              "content": [
                {
                  "type": "text",
                  "text": "Hi"
                }
              ]
            }
          ],
          "temperature": 0.5,
          "top_p": 0.9,
          "top_k": 40,
          "max_tokens": 2000,
          "stop_sequences": [
            "END"
          ]
        }
      }
    },
    {
      "name": "responses_structured_output",
      "description": "Responses API: structured output uses text.format.json_schema",
      "stage": "wire",
      "provider": "openai",
      "targetApi": "responses",
      "input": {
        "agent": { "model": { "provider": "openai" } },
        "apiType": "responses",
        "model_id": "gpt-4o",
        "messages": [
          {
            "role": "user",
            "content": [
              {
                "kind": "text",
                "value": "Give me data"
              }
            ]
          }
        ],
        "tools": [],
        "options": {},
        "outputs": [
          {
            "name": "city",
            "kind": "string"
          },
          {
            "name": "temp",
            "kind": "integer"
          }
        ]
      },
      "expected": {
        "request_body": {
          "model": "gpt-4o",
          "input": [
            {
              "role": "user",
              "content": "Give me data"
            }
          ],
          "text": {
            "format": {
              "type": "json_schema",
              "name": "structured_output",
              "schema": {
                "type": "object",
                "properties": {
                  "city": {
                    "type": [
                      "string",
                      "null"
                    ]
                  },
                  "temp": {
                    "type": [
                      "integer",
                      "null"
                    ]
                  }
                },
                "required": [
                  "city",
                  "temp"
                ],
                "additionalProperties": false
              },
              "strict": true
            }
          }
        }
      }
    },
    {
      "name": "responses_reasoning_effort",
      "description": "§7.4.2 — Responses API: reasoningEffort MUST nest as reasoning.effort; the flat Chat Completions key reasoning_effort MUST be absent (the API rejects it with 400).",
      "stage": "wire",
      "provider": "openai",
      "targetApi": "responses",
      "input": {
        "agent": { "model": { "provider": "openai" } },
        "apiType": "responses",
        "model_id": "gpt-5",
        "messages": [
          {
            "role": "user",
            "content": [
              {
                "kind": "text",
                "value": "Think briefly"
              }
            ]
          }
        ],
        "tools": [],
        "options": {
          "maxOutputTokens": 256,
          "reasoningEffort": "low"
        },
        "outputs": []
      },
      "expected": {
        "request_body": {
          "model": "gpt-5",
          "input": [
            {
              "role": "user",
              "content": "Think briefly"
            }
          ],
          "max_output_tokens": 256,
          "reasoning": {
            "effort": "low"
          }
        }
      }
    },
    {
      "name": "responses_reasoning_effort_merges_additional_properties",
      "description": "§7.4.2 — Responses API: additionalProperties deep-merge into the reasoning container; typed reasoningEffort wins over a conflicting passthrough effort, and sibling keys such as summary survive.",
      "stage": "wire",
      "provider": "openai",
      "targetApi": "responses",
      "input": {
        "agent": { "model": { "provider": "openai" } },
        "apiType": "responses",
        "model_id": "gpt-5",
        "messages": [
          {
            "role": "user",
            "content": [
              {
                "kind": "text",
                "value": "Think briefly"
              }
            ]
          }
        ],
        "tools": [],
        "options": {
          "reasoningEffort": "low",
          "additionalProperties": {
            "reasoning": {
              "effort": "high",
              "summary": "auto"
            }
          }
        },
        "outputs": []
      },
      "expected": {
        "request_body": {
          "model": "gpt-5",
          "input": [
            {
              "role": "user",
              "content": "Think briefly"
            }
          ],
          "reasoning": {
            "effort": "low",
            "summary": "auto"
          }
        }
      }
    },
    {
      "name": "embedding_wire_multiple_messages",
      "description": "§7.2 — Embedding request from prepared messages: each message contributes its text content as one input, in order; non-text parts are ignored and messages without text are skipped. Multiple inputs are sent as an array of strings.",
      "stage": "wire",
      "provider": "openai",
      "targetApi": "embedding",
      "input": {
        "agent": { "model": { "provider": "openai" } },
        "apiType": "embedding",
        "model_id": "text-embedding-3-small",
        "messages": [
          {
            "role": "system",
            "content": [
              { "kind": "text", "value": "first" }
            ]
          },
          {
            "role": "user",
            "content": [
              { "kind": "text", "value": "second" },
              { "kind": "image", "value": "https://example.com/cat.png" }
            ]
          },
          {
            "role": "user",
            "content": [
              { "kind": "image", "value": "https://example.com/dog.png" }
            ]
          },
          {
            "role": "user",
            "content": [
              { "kind": "text", "value": "third" }
            ]
          }
        ],
        "tools": [],
        "options": {},
        "outputs": []
      },
      "expected": {
        "request_body": {
          "model": "text-embedding-3-small",
          "input": ["first", "second", "third"]
        }
      }
    },
    {
      "name": "foundry_responses_simple",
      "description": "§7.4 — Foundry with apiType responses builds the same Responses request body as OpenAI; the deployment name is sent as model.",
      "stage": "wire",
      "provider": "foundry",
      "targetApi": "responses",
      "input": {
        "agent": { "model": { "provider": "foundry" } },
        "apiType": "responses",
        "model_id": "my-deployment",
        "messages": [
          {
            "role": "system",
            "content": [
              { "kind": "text", "value": "Be helpful" }
            ]
          },
          {
            "role": "user",
            "content": [
              { "kind": "text", "value": "Hello" }
            ]
          }
        ],
        "tools": [],
        "options": {},
        "outputs": []
      },
      "expected": {
        "request_body": {
          "model": "my-deployment",
          "instructions": "Be helpful",
          "input": [
            {
              "role": "user",
              "content": "Hello"
            }
          ]
        }
      }
    },
    {
      "name": "stream_from_additional_properties",
      "description": "§7.1.5 — options.additionalProperties.stream = true requests a streaming response: the request body carries stream: true.",
      "stage": "wire",
      "provider": "openai",
      "targetApi": "chat",
      "input": {
        "agent": { "model": { "provider": "openai" } },
        "apiType": "chat",
        "model_id": "gpt-4o-mini",
        "messages": [
          {
            "role": "user",
            "content": [
              { "kind": "text", "value": "Hello" }
            ]
          }
        ],
        "tools": [],
        "options": {
          "additionalProperties": { "stream": true }
        },
        "outputs": []
      },
      "expected": {
        "request_body": {
          "model": "gpt-4o-mini",
          "messages": [
            {
              "role": "user",
              "content": "Hello"
            }
          ],
          "stream": true
        }
      }
    }
  ]
  """;

// ToolRoundTripVectors pin the handoff between an executor's formatToolMessages
// (spec §9.4) and the same executor's request serialization (spec §9.5). The
// adapter calls the provider's real formatToolMessages with input.raw_response,
// input.tool_calls, input.tool_results and input.text_content, then builds the
// real request body from ONLY the returned messages and reports
// { messages: request_body.messages }. Adapters MUST NOT synthesize message
// metadata or re-implement the wire mapping.
const ToolRoundTripVectors = """
  [
    {
      "name": "anthropic_tool_round_trip_preserves_blocks",
      "description": "§9.4/§9.5 — the assistant turn replays the response's original content blocks verbatim (thinking signature and interleaved text included) and every tool result is batched into ONE user message of tool_result blocks",
      "stage": "tool_round_trip",
      "provider": "anthropic",
      "input": {
        "agent": { "model": { "provider": "anthropic", "id": "claude-sonnet-4-20250514" } },
        "raw_response": {
          "id": "msg_round_trip_01",
          "type": "message",
          "role": "assistant",
          "model": "claude-sonnet-4-20250514",
          "content": [
            { "type": "thinking", "thinking": "Two cities, two calls.", "signature": "sig-round-trip-01" },
            { "type": "text", "text": "Checking Seattle." },
            { "type": "tool_use", "id": "toolu_01", "name": "get_weather", "input": { "city": "Seattle" } },
            { "type": "text", "text": "And Paris." },
            { "type": "tool_use", "id": "toolu_02", "name": "get_weather", "input": { "city": "Paris" } }
          ],
          "stop_reason": "tool_use",
          "usage": { "input_tokens": 20, "output_tokens": 40 }
        },
        "tool_calls": [
          { "id": "toolu_01", "name": "get_weather", "arguments": "{\\"city\\":\\"Seattle\\"}" },
          { "id": "toolu_02", "name": "get_weather", "arguments": "{\\"city\\":\\"Paris\\"}" }
        ],
        "tool_results": ["72F and sunny", "59F and cloudy"],
        "text_content": "Checking Seattle.And Paris."
      },
      "expected": {
        "messages": [
          {
            "role": "assistant",
            "content": [
              { "type": "thinking", "thinking": "Two cities, two calls.", "signature": "sig-round-trip-01" },
              { "type": "text", "text": "Checking Seattle." },
              { "type": "tool_use", "id": "toolu_01", "name": "get_weather", "input": { "city": "Seattle" } },
              { "type": "text", "text": "And Paris." },
              { "type": "tool_use", "id": "toolu_02", "name": "get_weather", "input": { "city": "Paris" } }
            ]
          },
          {
            "role": "user",
            "content": [
              { "type": "tool_result", "tool_use_id": "toolu_01", "content": "72F and sunny" },
              { "type": "tool_result", "tool_use_id": "toolu_02", "content": "59F and cloudy" }
            ]
          }
        ]
      }
    }
  ]
  """;
