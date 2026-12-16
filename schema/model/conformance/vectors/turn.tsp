import "@typra/emitter";

namespace Prompty.Conformance.Vectors;

// Behavior vectors migrated from spec/vectors/engine/turn_vectors.json — bound to TurnRunner.runTurn.
// Authored as a JSON-STRING vector set (Typra 0.7.0+ affordance): a triple-quoted
// constant Typra parses into vector entries, so raw provider/agent payloads with
// keyword keys (e.g. "model") are first-class. @vector inputs are opaque (unknown),
// JSON-compared conformance evidence emitted into the cross-runtime vectors.json.
const TurnVectors = """
  [
    {
      "name": "final_output",
      "stage": "turn",
      "input": {
        "messages": [
          {
            "role": "user",
            "content": "Hello"
          }
        ],
        "model": [
          {
            "output": "Hello back"
          }
        ]
      },
      "expected": {
        "status": "success",
        "output": "Hello back",
        "iterations": 1,
        "snapshots": 1,
        "snapshotStablePrefixes": [
          1
        ],
        "toolResults": 0,
        "commitAssistantText": [
          "Hello back"
        ],
        "eventKinds": [
          "turn_started",
          "context_prepared",
          "model_invocation_started",
          "model_invocation_completed",
          "checkpoint_created",
          "turn_committed",
          "post_commit_started",
          "post_commit_completed"
        ]
      }
    },
    {
      "name": "memory_context_is_model_visible",
      "stage": "turn",
      "input": {
        "messages": [
          {
            "role": "user",
            "content": "What should I remember?"
          }
        ],
        "memory": {
          "store": {
            "entries": [
              {
                "content": "User prefers concise answers",
                "category": "core"
              },
              {
                "content": "Historical deploy summary",
                "category": "archival",
                "tags": ["deploy"]
              }
            ]
          }
        },
        "model": [
          {
            "output": "Use the memory context"
          }
        ]
      },
      "expected": {
        "status": "success",
        "output": "Use the memory context",
        "iterations": 1,
        "snapshots": 1,
        "snapshotStablePrefixes": [
          2
        ],
        "toolResults": 0,
        "providerMessages": [
          {
            "role": "system",
            "content": "## Memory\\n- User prefers concise answers\\n"
          },
          {
            "role": "user",
            "content": "What should I remember?"
          }
        ]
      }
    },
    {
      "name": "ordered_tool_round",
      "stage": "turn",
      "input": {
        "messages": [
          {
            "role": "user",
            "content": "Add two values"
          }
        ],
        "model": [
          {
            "assistant": "I will use the tools.",
            "tools": [
              {
                "id": "call-a",
                "name": "echo",
                "arguments": {
                  "value": "A"
                }
              },
              {
                "id": "call-b",
                "name": "echo",
                "arguments": {
                  "value": "B"
                }
              }
            ]
          },
          {
            "output": "A then B"
          }
        ],
        "toolOutputs": {
          "call-a": "A",
          "call-b": "B"
        }
      },
      "expected": {
        "status": "success",
        "output": "A then B",
        "iterations": 2,
        "snapshots": 2,
        "snapshotStablePrefixes": [
          1,
          1
        ],
        "toolResults": 2,
        "toolResultOrder": [
          "call-a",
          "call-b"
        ],
        "commitAssistantText": [
          "I will use the tools.",
          "A then B"
        ],
        "eventKinds": [
          "turn_started",
          "context_prepared",
          "model_invocation_started",
          "model_invocation_completed",
          "checkpoint_created",
          "permission_requested",
          "permission_resolved",
          "tool_execution_started",
          "tool_execution_completed",
          "checkpoint_created",
          "permission_requested",
          "permission_resolved",
          "tool_execution_started",
          "tool_execution_completed",
          "checkpoint_created",
          "tool_result_committed",
          "tool_result_committed",
          "conversation_updated",
          "checkpoint_created",
          "context_prepared",
          "model_invocation_started",
          "model_invocation_completed",
          "checkpoint_created",
          "turn_committed",
          "post_commit_started",
          "post_commit_completed"
        ]
      }
    },
    {
      "name": "permission_denial_is_model_visible",
      "stage": "turn",
      "input": {
        "messages": [
          {
            "role": "user",
            "content": "Read the protected resource"
          }
        ],
        "model": [
          {
            "tools": [
              {
                "id": "call-denied",
                "name": "protected",
                "arguments": {}
              }
            ]
          },
          {
            "output": "Permission was denied"
          }
        ],
        "denyTools": [
          "protected"
        ]
      },
      "expected": {
        "status": "success",
        "output": "Permission was denied",
        "iterations": 2,
        "snapshots": 2,
        "snapshotStablePrefixes": [
          1,
          1
        ],
        "toolResults": 1,
        "toolResultOrder": [
          "call-denied"
        ]
      }
    },
    {
      "name": "delegated_provider_state",
      "stage": "turn",
      "input": {
        "messages": [
          {
            "role": "user",
            "content": "Continue a provider-managed response"
          }
        ],
        "model": [
          {
            "tools": [
              {
                "id": "call-state",
                "name": "echo",
                "arguments": {
                  "value": "state"
                }
              }
            ],
            "nextPortability": "delegated",
            "delegatedState": [
              {
                "provider": "openai",
                "kind": "previous_response",
                "id": "resp_123"
              }
            ]
          },
          {
            "output": "continued"
          }
        ],
        "toolOutputs": {
          "call-state": "state"
        }
      },
      "expected": {
        "status": "success",
        "output": "continued",
        "iterations": 2,
        "snapshots": 2,
        "snapshotStablePrefixes": [
          1,
          1
        ],
        "snapshotPortability": [
          "portable",
          "delegated"
        ],
        "toolResults": 1,
        "toolResultOrder": [
          "call-state"
        ],
        "commitPortability": "delegated",
        "delegatedState": 1,
        "commitAssistantText": [
          "continued"
        ]
      }
    },
    {
      "name": "delegated_text_only",
      "stage": "turn",
      "description": "A delegated final response that carries no assistant messages still commits exactly one assistant message whose text is the final output. Delegation changes what is replayed to the provider, not what the turn records.",
      "input": {
        "messages": [
          {
            "role": "user",
            "content": "Answer from provider-managed state"
          }
        ],
        "model": [
          {
            "output": "delegated answer",
            "nextPortability": "delegated",
            "delegatedState": [
              {
                "provider": "openai",
                "kind": "previous_response",
                "id": "resp_text"
              }
            ]
          }
        ]
      },
      "expected": {
        "status": "success",
        "output": "delegated answer",
        "iterations": 1,
        "snapshots": 1,
        "snapshotStablePrefixes": [
          1
        ],
        "snapshotPortability": [
          "portable"
        ],
        "toolResults": 0,
        "commitPortability": "delegated",
        "delegatedState": 1,
        "commitAssistantText": [
          "delegated answer"
        ]
      }
    },
    {
      "name": "delegated_assistant_message_not_duplicated",
      "stage": "turn",
      "description": "When a delegated final response supplies its own assistant message, the turn commits that message once and does not also synthesize one from the output.",
      "input": {
        "messages": [
          {
            "role": "user",
            "content": "Answer with a provider message"
          }
        ],
        "model": [
          {
            "assistant": "provider answer",
            "output": "provider answer",
            "nextPortability": "delegated",
            "delegatedState": [
              {
                "provider": "openai",
                "kind": "previous_response",
                "id": "resp_message"
              }
            ]
          }
        ]
      },
      "expected": {
        "status": "success",
        "output": "provider answer",
        "iterations": 1,
        "snapshots": 1,
        "snapshotStablePrefixes": [1],
        "snapshotPortability": ["portable"],
        "toolResults": 0,
        "commitPortability": "delegated",
        "delegatedState": 1,
        "commitAssistantText": [
          "provider answer"
        ]
      }
    },
    {
      "name": "cancel_before_context",
      "stage": "turn",
      "input": {
        "messages": [
          {
            "role": "user",
            "content": "Do not invoke the model"
          }
        ],
        "model": [],
        "cancelBeforeRun": true
      },
      "expected": {
        "status": "cancelled",
        "iterations": 0,
        "snapshots": 0,
        "toolResults": 0,
        "eventKinds": [
          "turn_started",
          "turn_cancelled"
        ]
      }
    }
  ]
  """;
