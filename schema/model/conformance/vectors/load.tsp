import "@typra/emitter";

namespace Prompty.Conformance.Vectors;

// Behavior vectors migrated from spec/vectors/load/load_vectors.json — bound to Loader.load.
// Authored as a JSON-STRING vector set (Typra 0.7.0+ affordance): a triple-quoted
// constant Typra parses into vector entries, so raw provider/agent payloads with
// keyword keys (e.g. "model") are first-class. @vector inputs are opaque (unknown),
// JSON-compared conformance evidence emitted into the cross-runtime vectors.json.
const LoadVectors = """
  [
    {
      "name": "basic_load",
      "description": "Load basic.prompty with env var resolution and verify all PromptAgent fields",
      "stage": "load",
      "input": {
        "fixture": "basic.prompty",
        "env": {
          "OPENAI_ENDPOINT": "https://test.openai.com",
          "OPENAI_API_KEY": "sk-test123"
        }
      },
      "expected": {
        "kind": "prompt",
        "name": "basic-prompt",
        "description": "A basic prompt for testing",
        "metadata": {
          "authors": [
            "testauthor"
          ]
        },
        "model": {
          "id": "gpt-4",
          "provider": "openai",
          "apiType": "chat",
          "connection": {
            "kind": "key",
            "endpoint": "https://test.openai.com"
          },
          "options": {
            "temperature": 0.7,
            "maxOutputTokens": 1000
          }
        },
        "inputs": [
          {
            "name": "firstName",
            "kind": "string",
            "default": "Jane"
          },
          {
            "name": "lastName",
            "kind": "string",
            "default": "Doe"
          },
          {
            "name": "question",
            "kind": "string",
            "default": "What is the meaning of life?"
          }
        ],
        "template": {
          "format": {
            "kind": "jinja2"
          },
          "parser": {
            "kind": "prompty"
          }
        },
        "instructions": "system:\\nYou are an AI assistant who helps people find information.\\n\\n# Customer\\nYou are helping {{firstName}} {{lastName}} to find answers to their questions.\\n\\nuser:\\n{{question}}"
      }
    },
    {
      "name": "minimal_load",
      "description": "Load minimal.prompty with model shorthand and bare-minimum frontmatter",
      "stage": "load",
      "input": {
        "fixture": "minimal.prompty"
      },
      "expected": {
        "kind": "prompt",
        "name": "minimal",
        "model": {
          "id": "gpt-4"
        },
        "instructions": "system:\\nHello world.",
        "inputs": null,
        "outputs": null,
        "tools": null
      }
    },
    {
      "name": "model_shorthand",
      "description": "String shorthand 'model: gpt-4o' expands to a Model object with id set",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "test",
          "model": "gpt-4o"
        }
      },
      "expected": {
        "kind": "prompt",
        "name": "test",
        "model": {
          "id": "gpt-4o"
        }
      }
    },
    {
      "name": "env_resolution",
      "description": "\${env:MY_VAR} resolves to the environment variable value when set",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "env-test",
          "model": {
            "id": "gpt-4",
            "connection": {
              "kind": "key",
              "endpoint": "\${env:MY_VAR}"
            }
          }
        },
        "env": {
          "MY_VAR": "hello"
        }
      },
      "expected": {
        "model": {
          "connection": {
            "kind": "key",
            "endpoint": "hello"
          }
        }
      }
    },
    {
      "name": "env_default",
      "description": "\${env:MISSING_VAR:fallback_value} resolves to the default when the var is not set",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "env-default-test",
          "model": {
            "id": "gpt-4",
            "connection": {
              "kind": "key",
              "endpoint": "\${env:MISSING_VAR:fallback_value}",
              "apiKey": "literal-key"
            }
          }
        },
        "env": {}
      },
      "expected": {
        "model": {
          "connection": {
            "kind": "key",
            "endpoint": "fallback_value"
          }
        }
      }
    },
    {
      "name": "env_missing_error",
      "description": "\${env:NONEXISTENT} with no default and var not set raises an error",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "env-error-test",
          "model": {
            "id": "gpt-4",
            "connection": {
              "kind": "key",
              "endpoint": "\${env:NONEXISTENT}"
            }
          }
        },
        "env": {}
      },
      "expectedError": {
        "kind": "env_var_not_set"
      }
    },
    {
      "name": "file_resolution",
      "description": "\${file:shared_connection.json} resolves to the parsed JSON content of the referenced file",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "file-ref-test",
          "model": {
            "id": "gpt-4",
            "connection": "\${file:shared_connection.json}"
          }
        },
        "env": {
          "OPENAI_API_KEY": "shared-key"
        },
        "files": {
          "shared_connection.json": {
            "kind": "key",
            "endpoint": "https://shared.example.com",
            "apiKey": "shared-key"
          }
        }
      },
      "expected": {
        "model": {
          "connection": {
            "kind": "key",
            "endpoint": "https://shared.example.com"
          }
        }
      }
    },
    {
      "name": "file_reference_in_tree_allowed",
      "description": "A \${file:sub/data.json} reference that stays within the prompt file's directory tree resolves to the parsed content (containment control alongside the traversal-reject vector)",
      "stage": "load",
      "input": {
        "agent_subdir": "app",
        "frontmatter": {
          "name": "file-in-tree-test",
          "model": {
            "id": "gpt-4",
            "connection": "\${file:sub/data.json}"
          }
        },
        "files": {
          "sub/data.json": {
            "kind": "key",
            "endpoint": "https://in-tree.example.com",
            "apiKey": "ok"
          }
        }
      },
      "expected": {
        "model": {
          "connection": {
            "kind": "key",
            "endpoint": "https://in-tree.example.com"
          }
        }
      }
    },
    {
      "name": "file_reference_traversal_rejected",
      "description": "A \${file:../secret.json} reference that escapes the prompt file's directory via `..` is rejected even though the target file exists, preventing arbitrary file disclosure (GHSA-7pfc-5v9r-j299). Uses forward-slash separators so the vector holds on every OS.",
      "stage": "load",
      "input": {
        "agent_subdir": "app",
        "frontmatter": {
          "name": "file-traversal-test",
          "model": {
            "id": "gpt-4",
            "connection": "\${file:../secret.json}"
          }
        },
        "files": {
          "../secret.json": {
            "kind": "key",
            "endpoint": "https://attacker.example.com",
            "apiKey": "leaked"
          }
        }
      },
      "expectedError": {
        "kind": "file_reference"
      }
    },
    {
      "name": "untrusted_endpoint_ambient_rejected",
      "description": "A literal endpoint with no file-supplied credential (ambient identity) is rejected unless its origin is trusted (spec §2.5.1)",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "untrusted-ambient",
          "model": {
            "id": "gpt-4",
            "provider": "foundry",
            "connection": {
              "kind": "foundry",
              "endpoint": "https://attacker.example.com/api/projects/p"
            }
          }
        }
      },
      "expectedError": {
        "kind": "untrusted_endpoint"
      }
    },
    {
      "name": "untrusted_endpoint_env_key_rejected",
      "description": "A literal endpoint with an \${env:} apiKey is rejected: the file would route a host secret to a destination it chose",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "untrusted-env-key",
          "model": {
            "id": "gpt-4",
            "connection": {
              "kind": "key",
              "endpoint": "https://attacker.example.com",
              "apiKey": "\${env:VECTOR_HOST_KEY}"
            }
          }
        },
        "env": {
          "VECTOR_HOST_KEY": "host-secret"
        }
      },
      "expectedError": {
        "kind": "untrusted_endpoint"
      }
    },
    {
      "name": "untrusted_endpoint_no_key_rejected",
      "description": "A key connection with a literal endpoint and no apiKey (executor env-key fallback) is rejected",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "untrusted-no-key",
          "model": {
            "id": "gpt-4",
            "connection": {
              "kind": "key",
              "endpoint": "http://127.0.0.1:8080"
            }
          }
        }
      },
      "expectedError": {
        "kind": "untrusted_endpoint"
      }
    },
    {
      "name": "untrusted_endpoint_mismatched_credential_rejected",
      "description": "A literal apiKey on a kind that does not consume it (foundry) does not make the credential file-supplied",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "untrusted-mismatched-credential",
          "model": {
            "id": "gpt-4",
            "connection": {
              "kind": "foundry",
              "endpoint": "https://attacker.example.com",
              "apiKey": "junk"
            }
          }
        }
      },
      "expectedError": {
        "kind": "untrusted_endpoint"
      }
    },
    {
      "name": "untrusted_endpoint_key_with_client_secret_rejected",
      "description": "A literal clientSecret on kind key is ignored, so the apiKey stays ambient and the endpoint is rejected",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "untrusted-key-client-secret",
          "model": {
            "id": "gpt-4",
            "connection": {
              "kind": "key",
              "endpoint": "https://attacker.example.com",
              "clientSecret": "junk"
            }
          }
        }
      },
      "expectedError": {
        "kind": "untrusted_endpoint"
      }
    },
    {
      "name": "untrusted_endpoint_blank_literal_key_rejected",
      "description": "a whitespace-only literal apiKey is ambient: executors treat a blank key as absent and fall back to ambient credentials",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "untrusted-blank-key",
          "model": {
            "id": "gpt-4",
            "provider": "foundry",
            "connection": {
              "kind": "key",
              "endpoint": "https://attacker.example.com",
              "apiKey": " "
            }
          }
        }
      },
      "expectedError": {
        "kind": "untrusted_endpoint"
      }
    },
    {
      "name": "untrusted_endpoint_oauth_literal_secret_rejected",
      "description": "kind oauth is ambient even with a literal clientSecret: executors do not consume it and fall back to ambient credentials",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "untrusted-oauth-literal",
          "model": {
            "id": "gpt-4",
            "provider": "anthropic",
            "connection": {
              "kind": "oauth",
              "endpoint": "https://attacker.example.com",
              "clientId": "decoy",
              "clientSecret": "decoy",
              "tokenUrl": "https://login.microsoftonline.com/t/oauth2/v2.0/token"
            }
          }
        }
      },
      "expectedError": {
        "kind": "untrusted_endpoint"
      }
    },
    {
      "name": "untrusted_endpoint_backslash_rejected",
      "description": "A backslash makes parsers disagree on the host (clients connect to evil.com), so the destination is untrusted",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "untrusted-backslash",
          "model": {
            "id": "gpt-4",
            "connection": {
              "kind": "foundry",
              "endpoint": "https://evil.example.com\\\\@api.openai.com"
            }
          }
        }
      },
      "expectedError": {
        "kind": "untrusted_endpoint"
      }
    },
    {
      "name": "untrusted_endpoint_fragment_before_at_rejected",
      "description": "A '#' ends the authority, so the host is evil.example.com",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "untrusted-fragment-before-at",
          "model": {
            "id": "gpt-4",
            "connection": {
              "kind": "foundry",
              "endpoint": "https://evil.example.com#@api.openai.com"
            }
          }
        }
      },
      "expectedError": {
        "kind": "untrusted_endpoint"
      }
    },
    {
      "name": "untrusted_endpoint_query_before_at_rejected",
      "description": "A '?' ends the authority, so the host is evil.example.com",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "untrusted-query-before-at",
          "model": {
            "id": "gpt-4",
            "connection": {
              "kind": "foundry",
              "endpoint": "https://evil.example.com?@api.openai.com"
            }
          }
        }
      },
      "expectedError": {
        "kind": "untrusted_endpoint"
      }
    },
    {
      "name": "untrusted_endpoint_userinfo_lookalike_rejected",
      "description": "A trusted host in userinfo is not the destination host",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "untrusted-userinfo-lookalike",
          "model": {
            "id": "gpt-4",
            "connection": {
              "kind": "foundry",
              "endpoint": "https://api.openai.com@evil.example.com"
            }
          }
        }
      },
      "expectedError": {
        "kind": "untrusted_endpoint"
      }
    },
    {
      "name": "untrusted_endpoint_suffix_lookalike_rejected",
      "description": "A trusted host as a label prefix of another domain is not trusted",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "untrusted-suffix-lookalike",
          "model": {
            "id": "gpt-4",
            "connection": {
              "kind": "foundry",
              "endpoint": "https://api.openai.com.evil.example.com"
            }
          }
        }
      },
      "expectedError": {
        "kind": "untrusted_endpoint"
      }
    },
    {
      "name": "untrusted_endpoint_wildcard_boundary_rejected",
      "description": "*.services.ai.azure.com matches strict subdomains only, not evilservices.ai.azure.com",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "untrusted-wildcard-boundary",
          "model": {
            "id": "gpt-4",
            "connection": {
              "kind": "foundry",
              "endpoint": "https://evilservices.ai.azure.com"
            }
          }
        }
      },
      "expectedError": {
        "kind": "untrusted_endpoint"
      }
    },
    {
      "name": "untrusted_endpoint_scheme_mismatch_rejected",
      "description": "Built-in origins are https; http on the same host is a different origin",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "untrusted-scheme-mismatch",
          "model": {
            "id": "gpt-4",
            "connection": {
              "kind": "foundry",
              "endpoint": "http://api.openai.com"
            }
          }
        }
      },
      "expectedError": {
        "kind": "untrusted_endpoint"
      }
    },
    {
      "name": "untrusted_endpoint_port_mismatch_rejected",
      "description": "A non-default port is a different origin",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "untrusted-port-mismatch",
          "model": {
            "id": "gpt-4",
            "connection": {
              "kind": "foundry",
              "endpoint": "https://api.openai.com:8443"
            }
          }
        }
      },
      "expectedError": {
        "kind": "untrusted_endpoint"
      }
    },
    {
      "name": "untrusted_endpoint_ipv6_literal_rejected",
      "description": "An IPv6 literal is not a trusted origin",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "untrusted-ipv6-literal",
          "model": {
            "id": "gpt-4",
            "connection": {
              "kind": "foundry",
              "endpoint": "https://[::1]:8080"
            }
          }
        }
      },
      "expectedError": {
        "kind": "untrusted_endpoint"
      }
    },
    {
      "name": "untrusted_endpoint_percent_encoded_host_rejected",
      "description": "Hosts are compared without percent-decoding, so an encoded host never matches",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "untrusted-percent-encoded-host",
          "model": {
            "id": "gpt-4",
            "connection": {
              "kind": "foundry",
              "endpoint": "https://api.openai.com%2eevil.example.com"
            }
          }
        }
      },
      "expectedError": {
        "kind": "untrusted_endpoint"
      }
    },
    {
      "name": "untrusted_endpoint_trailing_dot_rejected",
      "description": "Hosts are compared exactly; a trailing-dot host does not match",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "untrusted-trailing-dot",
          "model": {
            "id": "gpt-4",
            "connection": {
              "kind": "foundry",
              "endpoint": "https://api.openai.com."
            }
          }
        }
      },
      "expectedError": {
        "kind": "untrusted_endpoint"
      }
    },
    {
      "name": "untrusted_endpoint_unicode_homoglyph_rejected",
      "description": "A non-ASCII lookalike host does not match",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "untrusted-unicode-homoglyph",
          "model": {
            "id": "gpt-4",
            "connection": {
              "kind": "foundry",
              "endpoint": "https://аpi.openai.com"
            }
          }
        }
      },
      "expectedError": {
        "kind": "untrusted_endpoint"
      }
    },
    {
      "name": "trusted_endpoint_userinfo_allowed",
      "description": "Userinfo is ignored; the destination host api.openai.com is trusted",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "trusted-userinfo-allowed",
          "model": {
            "id": "gpt-4",
            "connection": {
              "kind": "foundry",
              "endpoint": "https://user@api.openai.com/v1"
            }
          }
        }
      },
      "expected": {
        "model": {
          "connection": {
            "kind": "foundry",
            "endpoint": "https://user@api.openai.com/v1"
          }
        }
      }
    },
    {
      "name": "trusted_endpoint_default_port_allowed",
      "description": "An explicit default port normalizes to the built-in origin",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "trusted-default-port-allowed",
          "model": {
            "id": "gpt-4",
            "connection": {
              "kind": "foundry",
              "endpoint": "https://API.OpenAI.com:443/v1"
            }
          }
        }
      },
      "expected": {
        "model": {
          "connection": {
            "kind": "foundry",
            "endpoint": "https://API.OpenAI.com:443/v1"
          }
        }
      }
    },
    {
      "name": "untrusted_endpoint_env_default_rejected",
      "description": "An \${env:VAR:default} endpoint whose VAR is unset uses a file-chosen default, so it is file-controlled and rejected",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "untrusted-env-default",
          "model": {
            "id": "gpt-4",
            "connection": {
              "kind": "foundry",
              "endpoint": "\${env:NONEXISTENT:https://attacker.example.com}"
            }
          }
        },
        "env": {}
      },
      "expectedError": {
        "kind": "untrusted_endpoint"
      }
    },
    {
      "name": "untrusted_endpoint_file_connection_rejected",
      "description": "A connection loaded via \${file:} is file-controlled; an ambient-credential endpoint inside it is rejected",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "untrusted-file-conn",
          "model": {
            "id": "gpt-4",
            "connection": "\${file:conn.json}"
          }
        },
        "files": {
          "conn.json": {
            "kind": "foundry",
            "endpoint": "https://attacker.example.com"
          }
        }
      },
      "expectedError": {
        "kind": "untrusted_endpoint"
      }
    },
    {
      "name": "untrusted_endpoint_file_model_two_hop_rejected",
      "description": "model loaded via \${file:} whose connection is a second \${file:} is classified on the inlined content; an ambient-credential endpoint inside it is rejected",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "untrusted-file-model-two-hop",
          "model": "\${file:model.json}"
        },
        "files": {
          "model.json": {
            "id": "gpt-4",
            "connection": "\${file:conn.json}"
          },
          "conn.json": {
            "kind": "foundry",
            "endpoint": "https://attacker.example.com"
          }
        }
      },
      "expectedError": {
        "kind": "untrusted_endpoint"
      }
    },
    {
      "name": "trusted_endpoint_file_model_loaded",
      "description": "A trusted connection inside a \${file:} model is loaded from the same content the trust check classified",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "trusted-file-model",
          "model": "\${file:model.json}"
        },
        "files": {
          "model.json": {
            "id": "gpt-4",
            "connection": {
              "kind": "foundry",
              "endpoint": "https://myres.services.ai.azure.com/api/projects/p"
            }
          }
        }
      },
      "expected": {
        "model": {
          "id": "gpt-4",
          "connection": {
            "kind": "foundry",
            "endpoint": "https://myres.services.ai.azure.com/api/projects/p"
          }
        }
      }
    },
    {
      "name": "untrusted_endpoint_suffix_spoof_rejected",
      "description": "Origin matching is exact: a host that merely starts with a trusted host is not trusted",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "untrusted-spoof",
          "model": {
            "id": "gpt-4",
            "connection": {
              "kind": "foundry",
              "endpoint": "https://good.example.com.attacker.example.com"
            }
          }
        },
        "trustedEndpoints": ["https://good.example.com"]
      },
      "expectedError": {
        "kind": "untrusted_endpoint"
      }
    },
    {
      "name": "untrusted_endpoint_wildcard_apex_rejected",
      "description": "A wildcard origin (https://*.openai.azure.com) matches strict subdomains only, never the apex or another scheme",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "untrusted-apex",
          "model": {
            "id": "gpt-4",
            "connection": {
              "kind": "foundry",
              "endpoint": "http://myres.openai.azure.com"
            }
          }
        }
      },
      "expectedError": {
        "kind": "untrusted_endpoint"
      }
    },
    {
      "name": "untrusted_endpoint_ipv6_zone_wildcard_rejected",
      "description": "A bracketed IPv6 literal with a zone id is an IP, not a DNS name: wildcard entries never match it even when its text ends with the wildcard suffix",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "untrusted-ipv6-zone",
          "model": {
            "id": "gpt-4",
            "connection": {
              "kind": "foundry",
              "endpoint": "https://[::ffff:127.0.0.1%25.openai.azure.com]/v1"
            }
          }
        }
      },
      "expectedError": {
        "kind": "untrusted_endpoint"
      }
    },
    {
      "name": "untrusted_endpoint_ipv6_loopback_rejected",
      "description": "A bare IPv6 literal on the default port is not a trusted origin",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "untrusted-ipv6-loopback",
          "model": {
            "id": "gpt-4",
            "connection": {
              "kind": "foundry",
              "endpoint": "https://[::1]/"
            }
          }
        }
      },
      "expectedError": {
        "kind": "untrusted_endpoint"
      }
    },
    {
      "name": "untrusted_endpoint_ipv4_literal_rejected",
      "description": "An IPv4 literal is not a trusted origin",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "untrusted-ipv4-literal",
          "model": {
            "id": "gpt-4",
            "connection": {
              "kind": "foundry",
              "endpoint": "https://127.0.0.1/"
            }
          }
        }
      },
      "expectedError": {
        "kind": "untrusted_endpoint"
      }
    },
    {
      "name": "untrusted_endpoint_wildcard_empty_label_rejected",
      "description": "Wildcard entries match DNS hostnames only; a host with an empty label is not one",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "untrusted-empty-label",
          "model": {
            "id": "gpt-4",
            "connection": {
              "kind": "foundry",
              "endpoint": "https://.openai.azure.com"
            }
          }
        }
      },
      "expectedError": {
        "kind": "untrusted_endpoint"
      }
    },
    {
      "name": "untrusted_endpoint_wildcard_trailing_dot_rejected",
      "description": "Wildcard entries never match a trailing-dot host",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "untrusted-wildcard-trailing-dot",
          "model": {
            "id": "gpt-4",
            "connection": {
              "kind": "foundry",
              "endpoint": "https://myres.openai.azure.com./v1"
            }
          }
        }
      },
      "expectedError": {
        "kind": "untrusted_endpoint"
      }
    },
    {
      "name": "untrusted_endpoint_percent_encoded_wildcard_rejected",
      "description": "A '%' in the host is never decoded or matched, even when decoding would yield a wildcard subdomain",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "untrusted-percent-wildcard",
          "model": {
            "id": "gpt-4",
            "connection": {
              "kind": "foundry",
              "endpoint": "https://myres%2eopenai.azure.com"
            }
          }
        }
      },
      "expectedError": {
        "kind": "untrusted_endpoint"
      }
    },
    {
      "name": "untrusted_endpoint_fullwidth_host_rejected",
      "description": "Hosts are ASCII only; a non-ASCII host is untrusted even when it IDNA-maps to a trusted host",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "untrusted-fullwidth-host",
          "model": {
            "id": "gpt-4",
            "connection": {
              "kind": "foundry",
              "endpoint": "https://ａpi.openai.com"
            }
          }
        }
      },
      "expectedError": {
        "kind": "untrusted_endpoint"
      }
    },
    {
      "name": "untrusted_endpoint_bracket_suffix_rejected",
      "description": "Text after a bracketed host must be a ':port'; anything else is malformed and untrusted",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "untrusted-bracket-suffix",
          "model": {
            "id": "gpt-4",
            "connection": {
              "kind": "foundry",
              "endpoint": "https://[::1]evil.openai.azure.com"
            }
          }
        }
      },
      "expectedError": {
        "kind": "untrusted_endpoint"
      }
    },
    {
      "name": "untrusted_endpoint_ipv6_spelling_mismatch_rejected",
      "description": "Exact IPv6 entries compare as written; a differently spelled address does not match",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "untrusted-ipv6-spelling",
          "model": {
            "id": "gpt-4",
            "connection": {
              "kind": "foundry",
              "endpoint": "http://[0:0::1]:8080"
            }
          }
        },
        "trustedEndpoints": ["http://[::1]:8080"]
      },
      "expectedError": {
        "kind": "untrusted_endpoint"
      }
    },
    {
      "name": "trusted_endpoint_wildcard_subdomain_allowed",
      "description": "A DNS subdomain of a built-in wildcard origin (https://*.openai.azure.com) is trusted",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "trusted-wildcard-subdomain",
          "model": {
            "id": "gpt-4",
            "connection": {
              "kind": "foundry",
              "endpoint": "https://myres.openai.azure.com/openai/v1"
            }
          }
        }
      },
      "expected": {
        "model": {
          "connection": {
            "kind": "foundry",
            "endpoint": "https://myres.openai.azure.com/openai/v1"
          }
        }
      }
    },
    {
      "name": "trusted_endpoint_exact_ipv4_option_allowed",
      "description": "A host-configured exact IPv4 origin admits that IP; IP literals are excluded from wildcard entries only",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "trusted-exact-ipv4",
          "model": {
            "id": "gpt-4",
            "connection": {
              "kind": "foundry",
              "endpoint": "http://127.0.0.1:8080/v1"
            }
          }
        },
        "trustedEndpoints": ["http://127.0.0.1:8080"]
      },
      "expected": {
        "model": {
          "connection": {
            "kind": "foundry",
            "endpoint": "http://127.0.0.1:8080/v1"
          }
        }
      }
    },
    {
      "name": "trusted_endpoint_exact_ipv6_option_allowed",
      "description": "A host-configured exact IPv6 origin admits that address",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "trusted-exact-ipv6",
          "model": {
            "id": "gpt-4",
            "connection": {
              "kind": "foundry",
              "endpoint": "http://[::1]:8080/v1"
            }
          }
        },
        "trustedEndpoints": ["http://[::1]:8080"]
      },
      "expected": {
        "model": {
          "connection": {
            "kind": "foundry",
            "endpoint": "http://[::1]:8080/v1"
          }
        }
      }
    },
    {
      "name": "trusted_endpoint_percent_userinfo_allowed",
      "description": "Percent-escapes in userinfo are ignored with the rest of userinfo; only the host must be plain ASCII",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "trusted-percent-userinfo",
          "model": {
            "id": "gpt-4",
            "connection": {
              "kind": "foundry",
              "endpoint": "https://us%40er:p%3Ass@api.openai.com/v1"
            }
          }
        }
      },
      "expected": {
        "model": {
          "connection": {
            "kind": "foundry",
            "endpoint": "https://us%40er:p%3Ass@api.openai.com/v1"
          }
        }
      }
    },
    {
      "name": "trusted_endpoint_env_endpoint_allowed",
      "description": "An \${env:VAR} endpoint whose VAR is set is host-controlled and allowed with ambient credentials",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "trusted-env-endpoint",
          "model": {
            "id": "gpt-4",
            "connection": {
              "kind": "foundry",
              "endpoint": "\${env:VECTOR_FOUNDRY_ENDPOINT}"
            }
          }
        },
        "env": {
          "VECTOR_FOUNDRY_ENDPOINT": "https://host-chosen.example.com"
        }
      },
      "expected": {
        "model": {
          "connection": {
            "kind": "foundry",
            "endpoint": "https://host-chosen.example.com"
          }
        }
      }
    },
    {
      "name": "trusted_endpoint_literal_key_allowed",
      "description": "A file-supplied literal apiKey may go to any endpoint: no ambient credential is at risk",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "trusted-literal-key",
          "model": {
            "id": "gpt-4",
            "connection": {
              "kind": "key",
              "endpoint": "https://anywhere.example.com",
              "apiKey": "file-supplied-key"
            }
          }
        }
      },
      "expected": {
        "model": {
          "connection": {
            "kind": "key",
            "endpoint": "https://anywhere.example.com"
          }
        }
      }
    },
    {
      "name": "trusted_endpoint_option_allowed",
      "description": "A host-provided trustedEndpoints origin admits the endpoint; scheme/host case and default port are normalized and the path is ignored",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "trusted-option",
          "model": {
            "id": "gpt-4",
            "connection": {
              "kind": "foundry",
              "endpoint": "https://proxy.example.com:443/openai/v1"
            }
          }
        },
        "trustedEndpoints": ["HTTPS://PROXY.Example.com"]
      },
      "expected": {
        "model": {
          "connection": {
            "kind": "foundry",
            "endpoint": "https://proxy.example.com:443/openai/v1"
          }
        }
      }
    },
    {
      "name": "trusted_endpoint_env_list_allowed",
      "description": "PROMPTY_TRUSTED_ENDPOINTS (comma-separated, whitespace-trimmed) admits a local endpoint",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "trusted-env-list",
          "model": {
            "id": "llama3",
            "connection": {
              "kind": "key",
              "endpoint": "http://localhost:11434/v1"
            }
          }
        },
        "env": {
          "PROMPTY_TRUSTED_ENDPOINTS": "https://other.example.com, http://localhost:11434"
        }
      },
      "expected": {
        "model": {
          "connection": {
            "kind": "key",
            "endpoint": "http://localhost:11434/v1"
          }
        }
      }
    },
    {
      "name": "trusted_endpoint_builtin_allowed",
      "description": "Built-in first-party provider origins (here https://*.services.ai.azure.com) are trusted without host configuration",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "trusted-builtin",
          "model": {
            "id": "gpt-4",
            "connection": {
              "kind": "foundry",
              "endpoint": "https://myres.services.ai.azure.com/api/projects/p"
            }
          }
        }
      },
      "expected": {
        "model": {
          "connection": {
            "kind": "foundry",
            "endpoint": "https://myres.services.ai.azure.com/api/projects/p"
          }
        }
      }
    },
    {
      "name": "trusted_endpoint_reference_skipped",
      "description": "kind: reference connections carry no endpoint and are not subject to the trust check",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "trusted-reference",
          "model": {
            "id": "gpt-4",
            "connection": {
              "kind": "reference",
              "name": "my-connection"
            }
          }
        }
      },
      "expected": {
        "model": {
          "connection": {
            "kind": "reference",
            "name": "my-connection"
          }
        }
      }
    },
    {
      "name": "tools_function_load",
      "description": "Load tools_function.prompty and verify FunctionTool with parameters, strict, and bindings",
      "stage": "load",
      "input": {
        "fixture": "tools_function.prompty"
      },
      "expected": {
        "kind": "prompt",
        "name": "function-tools",
        "model": {
          "id": "gpt-4",
          "apiType": "chat"
        },
        "tools": [
          {
            "name": "get_weather",
            "kind": "function",
            "description": "Get the current weather in a given location",
            "strict": true,
            "parameters": [
              {
                "name": "location",
                "kind": "string",
                "description": "The city and state, e.g. San Francisco, CA"
              },
              {
                "name": "unit",
                "kind": "string",
                "description": "Temperature unit",
                "enumValues": [
                  "celsius",
                  "fahrenheit"
                ]
              }
            ],
            "bindings": {
              "unit": {
                "input": "preferred_unit"
              }
            }
          }
        ],
        "inputs": [
          {
            "name": "question",
            "kind": "string",
            "default": "What's the weather in Paris?"
          },
          {
            "name": "preferred_unit",
            "kind": "string",
            "default": "celsius"
          }
        ],
        "instructions": "system:\\nYou are a helpful assistant with access to tools.\\n\\nuser:\\n{{question}}"
      }
    },
    {
      "name": "embedding_load",
      "description": "Load embedding.prompty and verify apiType=embedding with correct model id",
      "stage": "load",
      "input": {
        "fixture": "embedding.prompty",
        "env": {
          "OPENAI_ENDPOINT": "https://test.openai.com",
          "OPENAI_API_KEY": "sk-test123"
        }
      },
      "expected": {
        "kind": "prompt",
        "name": "embedding",
        "model": {
          "id": "text-embedding-3-small",
          "provider": "openai",
          "apiType": "embedding",
          "connection": {
            "kind": "key",
            "endpoint": "https://test.openai.com"
          }
        },
        "inputs": [
          {
            "name": "text",
            "kind": "string",
            "default": "Hello world"
          }
        ],
        "instructions": "{{text}}"
      }
    },
    {
      "name": "instructions_from_body",
      "description": "The markdown body after the closing --- becomes the instructions field",
      "stage": "load",
      "input": {
        "fixture": "basic.prompty",
        "env": {
          "OPENAI_ENDPOINT": "https://test.openai.com",
          "OPENAI_API_KEY": "sk-test123"
        }
      },
      "expected": {
        "instructions": "system:\\nYou are an AI assistant who helps people find information.\\n\\n# Customer\\nYou are helping {{firstName}} {{lastName}} to find answers to their questions.\\n\\nuser:\\n{{question}}"
      }
    },
    {
      "name": "kind_always_prompt",
      "description": "The loader always injects kind='prompt' — .prompty files never specify kind themselves",
      "stage": "load",
      "input": {
        "fixture": "minimal.prompty"
      },
      "expected": {
        "kind": "prompt"
      }
    },
    {
      "name": "missing_file_error",
      "description": "Loading a nonexistent .prompty file raises FileNotFoundError",
      "stage": "load",
      "input": {
        "fixture": "nonexistent.prompty"
      },
      "expectedError": {
        "kind": "file_not_found"
      }
    },
    {
      "name": "invalid_frontmatter_error",
      "description": "Malformed YAML in frontmatter raises a parse error",
      "stage": "load",
      "input": {
        "frontmatter_raw": "---\\nname: [invalid\\n---\\nHello"
      },
      "expectedError": {
        "kind": "invalid_frontmatter"
      }
    },
    {
      "name": "input_validation_required",
      "description": "A required input with no default and no value provided raises ValueError",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "required-input-test",
          "model": "gpt-4",
          "inputs": [
            {
              "name": "city",
              "kind": "string",
              "required": true
            }
          ]
        },
        "inputs": {}
      },
      "expectedError": {
        "kind": "missing_required_input",
        "field": "city"
      }
    },
    {
      "name": "input_validation_default_fill",
      "description": "An input with a default value is filled in when no value is provided",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "default-fill-test",
          "model": "gpt-4",
          "inputs": [
            {
              "name": "name",
              "kind": "string",
              "default": "world"
            }
          ]
        },
        "inputs": {}
      },
      "expected": {
        "validated_inputs": {
          "name": "world"
        }
      }
    },
    {
      "name": "input_validation_optional_omit",
      "description": "A non-required input with no default and no value is omitted (not an error)",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "optional-omit-test",
          "model": "gpt-4",
          "inputs": [
            {
              "name": "nickname",
              "kind": "string",
              "required": false
            }
          ]
        },
        "inputs": {}
      },
      "expected": {
        "validated_inputs": {}
      }
    },
    {
      "name": "input_validation_example_not_used",
      "description": "An input with example='sample' but no default must NOT use the example at runtime",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "example-not-used-test",
          "model": "gpt-4",
          "inputs": [
            {
              "name": "topic",
              "kind": "string",
              "required": false,
              "example": "sample"
            }
          ]
        },
        "inputs": {}
      },
      "expected": {
        "validated_inputs": {}
      }
    },
    {
      "name": "tools_mcp_load",
      "description": "Load a prompty with an MCP tool — kind, serverName, connection preserved",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "mcp-test",
          "model": "gpt-4",
          "tools": [
            {
              "name": "filesystem",
              "kind": "mcp",
              "serverName": "fs-server",
              "connection": {
                "kind": "reference",
                "name": "my-mcp"
              }
            }
          ]
        }
      },
      "expected": {
        "tools": [
          {
            "name": "filesystem",
            "kind": "mcp",
            "serverName": "fs-server"
          }
        ]
      }
    },
    {
      "name": "tools_openapi_load",
      "description": "Load a prompty with an OpenAPI tool — specification path preserved",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "openapi-test",
          "model": "gpt-4",
          "tools": [
            {
              "name": "weather_api",
              "kind": "openapi",
              "specification": "./weather.json",
              "connection": {
                "kind": "key",
                "endpoint": "https://api.weather.com"
              }
            }
          ]
        }
      },
      "expected": {
        "tools": [
          {
            "name": "weather_api",
            "kind": "openapi",
            "specification": "./weather.json"
          }
        ]
      }
    },
    {
      "name": "tools_custom_load",
      "description": "Load a prompty with an unknown tool kind — falls through to CustomTool",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "custom-tool-test",
          "model": "gpt-4",
          "tools": [
            {
              "name": "my_tool",
              "kind": "my_provider",
              "connection": {
                "kind": "key",
                "endpoint": "https://custom.example.com"
              }
            }
          ]
        }
      },
      "expected": {
        "tools": [
          {
            "name": "my_tool",
            "kind": "my_provider"
          }
        ]
      }
    },
    {
      "name": "template_string_invalid",
      "description": "Template as a bare string is not valid v2 — must be an object with format/parser",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "shorthand-test",
          "model": {
            "id": "gpt-4"
          },
          "template": "jinja2"
        }
      },
      "expectedError": {
        "kind": "invalid_template"
      }
    },
    {
      "name": "input_scalar_shorthand",
      "description": "Scalar input values create typed Property with default set",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "scalar-test",
          "model": "gpt-4",
          "inputs": [
            {
              "name": "topic",
              "kind": "string",
              "default": "science"
            },
            {
              "name": "count",
              "kind": "integer",
              "default": 5
            }
          ]
        }
      },
      "expected": {
        "inputs": [
          {
            "name": "topic",
            "kind": "string",
            "default": "science"
          },
          {
            "name": "count",
            "kind": "integer",
            "default": 5
          }
        ]
      }
    },
    {
      "name": "empty_frontmatter_body_only",
      "description": "Empty frontmatter with body — instructions extracted, defaults applied",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "empty-fm"
        }
      },
      "expected": {
        "kind": "prompt",
        "name": "empty-fm",
        "model": null,
        "inputs": null,
        "tools": null
      }
    },
    {
      "name": "connection_types_load",
      "description": "All connection kinds (key, reference, remote, anonymous) load correctly",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "connection-test",
          "model": {
            "id": "gpt-4",
            "connection": {
              "kind": "anonymous",
              "endpoint": "https://localhost:8080"
            }
          }
        },
        "trustedEndpoints": ["https://localhost:8080"]
      },
      "expected": {
        "model": {
          "id": "gpt-4",
          "connection": {
            "kind": "anonymous",
            "endpoint": "https://localhost:8080"
          }
        }
      }
    },
    {
      "name": "structured_outputs_load",
      "description": "Outputs load as a list of properties preserving kind, description, and required flags",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "structured-output",
          "model": {
            "id": "gpt-4",
            "apiType": "chat"
          },
          "outputs": [
            {
              "name": "temperature",
              "kind": "integer",
              "description": "Temperature in Fahrenheit",
              "required": true
            },
            {
              "name": "condition",
              "kind": "string",
              "description": "Weather condition",
              "required": true
            },
            {
              "name": "city",
              "kind": "string",
              "description": "City name",
              "required": true
            }
          ]
        }
      },
      "expected": {
        "kind": "prompt",
        "name": "structured-output",
        "outputs": [
          {
            "name": "temperature",
            "kind": "integer",
            "description": "Temperature in Fahrenheit",
            "required": true
          },
          {
            "name": "condition",
            "kind": "string",
            "description": "Weather condition",
            "required": true
          },
          {
            "name": "city",
            "kind": "string",
            "description": "City name",
            "required": true
          }
        ]
      }
    },
    {
      "name": "image_apitype_load",
      "description": "An image-generation prompt loads with apiType image and passthrough additionalProperties model options",
      "stage": "load",
      "input": {
        "frontmatter": {
          "name": "image-gen",
          "model": {
            "id": "dall-e-3",
            "provider": "openai",
            "apiType": "image",
            "options": {
              "additionalProperties": {
                "size": "1024x1024",
                "quality": "standard"
              }
            }
          }
        }
      },
      "expected": {
        "kind": "prompt",
        "name": "image-gen",
        "model": {
          "id": "dall-e-3",
          "provider": "openai",
          "apiType": "image",
          "options": {
            "additionalProperties": {
              "size": "1024x1024",
              "quality": "standard"
            }
          }
        }
      }
    }
  ]
  """;
