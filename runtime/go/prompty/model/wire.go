// Hand-written pipeline layer: provider wire-format request building.
//
// Maps canonical agent inputs (provider, apiType, model, messages, tools,
// options, outputs) into a provider-specific request body — OpenAI chat /
// responses / embedding / image, and Anthropic messages. Mirrors the C#
// WireFormat + AnthropicExecutor reference builders.

package prompty

import (
	"errors"
	"fmt"
	"log"
	"strings"
)

// ModelIDRequiredKind is the vector-facing kind of a missing model.id error.
const ModelIDRequiredKind = "model_id_required"

// ModelIDMissingEmbeddingDefault identifies the deprecated OpenAI embedding
// fallback warning (spec §7.0). The fallback is removed in 2.3.0.
const ModelIDMissingEmbeddingDefault = "model_id_missing_embedding_default"

const deprecatedOpenAIEmbeddingModel = "text-embedding-ada-002"

// ModelIDRequiredError is the configuration error raised when a model is
// invoked without a usable model.id (spec §7.0).
type ModelIDRequiredError struct {
	Provider string
	APIType  string
}

// Kind returns the vector-facing error kind, "model_id_required".
func (e *ModelIDRequiredError) Kind() string { return ModelIDRequiredKind }

func (e *ModelIDRequiredError) Error() string {
	return fmt.Sprintf("model.id is required for provider '%s' apiType '%s'. Set model.id in the .prompty frontmatter (for Azure OpenAI / Foundry, set it to the deployment name).", e.Provider, e.APIType)
}

// IsModelIDRequired reports whether err is (or wraps) a ModelIDRequiredError.
func IsModelIDRequired(err error) bool {
	var target *ModelIDRequiredError
	return errors.As(err, &target)
}

// EmitModelWarning surfaces a model-selection warning to the caller. It writes
// to the standard logger by default; callers may replace it to route warnings
// elsewhere.
var EmitModelWarning = func(code string) {
	log.Printf("prompty: warning [%s]: model.id is not set; falling back to %s for an OpenAI embedding call. This fallback is deprecated and becomes an error in 2.3.0; set model.id in the .prompty frontmatter.", code, deprecatedOpenAIEmbeddingModel)
}

// SelectModelID returns the model id to send for provider/apiType (spec §7.0).
// A non-blank modelID is returned verbatim. An OpenAI embedding call with a
// missing id falls back to text-embedding-ada-002 and returns the
// ModelIDMissingEmbeddingDefault warning code. Any other missing id returns a
// *ModelIDRequiredError. provider is the actual provider (e.g. "foundry"), not
// the wire family.
func SelectModelID(provider, apiType, modelID string) (id string, warning string, err error) {
	if strings.TrimSpace(modelID) != "" {
		return modelID, "", nil
	}
	if apiType == "embedding" && provider == "openai" {
		return deprecatedOpenAIEmbeddingModel, ModelIDMissingEmbeddingDefault, nil
	}
	return "", "", &ModelIDRequiredError{Provider: provider, APIType: apiType}
}

// BuildWireRequest maps canonical inputs into a provider-specific request body,
// emitting any model-selection warnings via EmitModelWarning. See
// BuildWireRequestWithWarnings for the input shape.
func BuildWireRequest(input map[string]interface{}) (map[string]interface{}, error) {
	body, warnings, err := BuildWireRequestWithWarnings(input)
	for _, w := range warnings {
		EmitModelWarning(w)
	}
	return body, err
}

// BuildWireRequestWithWarnings maps canonical inputs into a provider-specific
// request body and returns model-selection warning codes without emitting them.
// The input map carries: provider (the actual provider, used for model
// selection and errors), wireFamily (optional; "anthropic" or "openai",
// defaulting from provider), apiType, model_id, messages, tools, options,
// outputs.
func BuildWireRequestWithWarnings(input map[string]interface{}) (map[string]interface{}, []string, error) {
	provider, _ := input["provider"].(string)
	family, _ := input["wireFamily"].(string)
	if family == "" {
		family = provider
	}
	apiType, _ := input["apiType"].(string)
	if apiType == "" {
		apiType = "chat"
	}
	rawID, _ := input["model_id"].(string)
	modelID, warning, err := SelectModelID(provider, apiType, rawID)
	if err != nil {
		return nil, nil, err
	}
	warnings := []string{}
	if warning != "" {
		warnings = append(warnings, warning)
	}
	messages := wireMapSlice(input["messages"])
	tools := wireMapSlice(input["tools"])
	outputs := wireMapSlice(input["outputs"])
	options, _ := input["options"].(map[string]interface{})

	if family == "anthropic" {
		return buildAnthropicWire(modelID, messages, tools, options), warnings, nil
	}
	switch apiType {
	case "chat", "agent":
		return buildOpenAIChatWire(modelID, messages, tools, options, outputs), warnings, nil
	case "responses":
		return buildOpenAIResponsesWire(modelID, messages, tools, options, outputs), warnings, nil
	case "embedding":
		return buildOpenAIEmbeddingWire(modelID, messages), warnings, nil
	case "image":
		return buildOpenAIImageWire(modelID, messages), warnings, nil
	}
	return nil, nil, fmt.Errorf("unsupported apiType %q for wire request", apiType)
}

// -----------------------------------------------------------------------------
// OpenAI chat completions
// -----------------------------------------------------------------------------

func buildOpenAIChatWire(modelID string, messages, tools []map[string]interface{}, options map[string]interface{}, outputs []map[string]interface{}) map[string]interface{} {
	body := map[string]interface{}{"model": modelID}
	applyOpenAIOptions(body, options)

	msgs := make([]interface{}, 0, len(messages))
	for _, m := range messages {
		role, _ := m["role"].(string)
		parts := wireMapSlice(m["content"])
		msgs = append(msgs, map[string]interface{}{"role": role, "content": openAIChatContent(parts)})
	}
	body["messages"] = msgs

	if wireTools := openAIChatTools(tools); wireTools != nil {
		body["tools"] = wireTools
	}
	if len(outputs) > 0 {
		body["response_format"] = map[string]interface{}{
			"type": "json_schema",
			"json_schema": map[string]interface{}{
				"name":   "structured_output",
				"strict": true,
				"schema": buildOutputSchema(outputs),
			},
		}
	}
	return body
}

// openAIChatContent collapses a single text part to a plain string, otherwise
// builds an array of typed content blocks.
func openAIChatContent(parts []map[string]interface{}) interface{} {
	if len(parts) == 1 && parts[0]["kind"] == "text" {
		return parts[0]["value"]
	}
	arr := make([]interface{}, 0, len(parts))
	for _, p := range parts {
		switch p["kind"] {
		case "text":
			arr = append(arr, map[string]interface{}{"type": "text", "text": p["value"]})
		case "image":
			arr = append(arr, map[string]interface{}{
				"type":      "image_url",
				"image_url": map[string]interface{}{"url": p["value"]},
			})
		case "audio":
			arr = append(arr, map[string]interface{}{
				"type": "input_audio",
				"input_audio": map[string]interface{}{
					"data":   p["value"],
					"format": audioFormat(p["mediaType"]),
				},
			})
		}
	}
	return arr
}

func openAIChatTools(tools []map[string]interface{}) []interface{} {
	if len(tools) == 0 {
		return nil
	}
	out := make([]interface{}, 0, len(tools))
	for _, t := range tools {
		fn := map[string]interface{}{"name": t["name"]}
		if d, ok := t["description"]; ok {
			fn["description"] = d
		}
		strict, _ := t["strict"].(bool)
		bindings, _ := t["bindings"].(map[string]interface{})
		fn["parameters"] = buildToolParamsSchema(wireMapSlice(t["parameters"]), strict, bindings)
		if strict {
			fn["strict"] = true
		}
		out = append(out, map[string]interface{}{"type": "function", "function": fn})
	}
	return out
}

// -----------------------------------------------------------------------------
// OpenAI responses API
// -----------------------------------------------------------------------------

func buildOpenAIResponsesWire(modelID string, messages, tools []map[string]interface{}, options map[string]interface{}, outputs []map[string]interface{}) map[string]interface{} {
	body := map[string]interface{}{"model": modelID}
	applyResponsesOptions(body, options)

	var systemTexts []string
	input := make([]interface{}, 0, len(messages))
	for _, m := range messages {
		role, _ := m["role"].(string)
		parts := wireMapSlice(m["content"])
		if role == "system" || role == "developer" {
			systemTexts = append(systemTexts, partsText(parts))
			continue
		}
		input = append(input, map[string]interface{}{"role": role, "content": openAIChatContent(parts)})
	}
	if len(systemTexts) > 0 {
		body["instructions"] = strings.Join(systemTexts, "\n")
	}
	body["input"] = input

	if wireTools := openAIResponsesTools(tools); wireTools != nil {
		body["tools"] = wireTools
	}
	if len(outputs) > 0 {
		body["text"] = map[string]interface{}{
			"format": map[string]interface{}{
				"type":   "json_schema",
				"name":   "structured_output",
				"schema": buildOutputSchema(outputs),
				"strict": true,
			},
		}
	}
	return body
}

func openAIResponsesTools(tools []map[string]interface{}) []interface{} {
	if len(tools) == 0 {
		return nil
	}
	out := make([]interface{}, 0, len(tools))
	for _, t := range tools {
		tool := map[string]interface{}{"type": "function", "name": t["name"]}
		if d, ok := t["description"]; ok {
			tool["description"] = d
		}
		strict, _ := t["strict"].(bool)
		bindings, _ := t["bindings"].(map[string]interface{})
		tool["parameters"] = buildToolParamsSchema(wireMapSlice(t["parameters"]), strict, bindings)
		if strict {
			tool["strict"] = true
		}
		out = append(out, tool)
	}
	return out
}

// -----------------------------------------------------------------------------
// OpenAI embedding + image
// -----------------------------------------------------------------------------

func buildOpenAIEmbeddingWire(modelID string, messages []map[string]interface{}) map[string]interface{} {
	texts := make([]string, 0, len(messages))
	for _, m := range messages {
		texts = append(texts, partsText(wireMapSlice(m["content"])))
	}
	var input interface{}
	if len(texts) == 1 {
		input = texts[0]
	} else {
		arr := make([]interface{}, 0, len(texts))
		for _, t := range texts {
			arr = append(arr, t)
		}
		input = arr
	}
	return map[string]interface{}{"model": modelID, "input": input}
}

func buildOpenAIImageWire(modelID string, messages []map[string]interface{}) map[string]interface{} {
	prompt := ""
	if len(messages) > 0 {
		prompt = partsText(wireMapSlice(messages[len(messages)-1]["content"]))
	}
	return map[string]interface{}{"model": modelID, "prompt": prompt}
}

// -----------------------------------------------------------------------------
// Anthropic messages
// -----------------------------------------------------------------------------

func buildAnthropicWire(modelID string, messages, tools []map[string]interface{}, options map[string]interface{}) map[string]interface{} {
	body := map[string]interface{}{"model": modelID}

	var systemTexts []string
	msgs := make([]interface{}, 0, len(messages))
	for _, m := range messages {
		role, _ := m["role"].(string)
		parts := wireMapSlice(m["content"])
		if role == "system" || role == "developer" {
			systemTexts = append(systemTexts, partsText(parts))
			continue
		}
		msgs = append(msgs, map[string]interface{}{"role": role, "content": anthropicContent(parts)})
	}
	if len(systemTexts) > 0 {
		body["system"] = strings.Join(systemTexts, "\n")
	}
	body["messages"] = msgs

	if wireTools := anthropicTools(tools); wireTools != nil {
		body["tools"] = wireTools
	}

	if options != nil {
		if opts, err := LoadModelOptions(options, NewLoadContext()); err == nil {
			for k, v := range opts.ToWire("anthropic") {
				body[k] = v
			}
		}
	}
	// Anthropic requires max_tokens; default when not supplied.
	if _, ok := body["max_tokens"]; !ok {
		body["max_tokens"] = 4096
	}
	return body
}

func anthropicContent(parts []map[string]interface{}) []interface{} {
	arr := make([]interface{}, 0, len(parts))
	for _, p := range parts {
		switch p["kind"] {
		case "text":
			arr = append(arr, map[string]interface{}{"type": "text", "text": p["value"]})
		case "image":
			arr = append(arr, map[string]interface{}{
				"type": "image",
				"source": map[string]interface{}{
					"type":       "base64",
					"media_type": p["mediaType"],
					"data":       p["value"],
				},
			})
		}
	}
	return arr
}

func anthropicTools(tools []map[string]interface{}) []interface{} {
	if len(tools) == 0 {
		return nil
	}
	out := make([]interface{}, 0, len(tools))
	for _, t := range tools {
		tool := map[string]interface{}{"name": t["name"]}
		if d, ok := t["description"]; ok {
			tool["description"] = d
		}
		bindings, _ := t["bindings"].(map[string]interface{})
		tool["input_schema"] = buildToolParamsSchema(wireMapSlice(t["parameters"]), false, bindings)
		out = append(out, tool)
	}
	return out
}

// -----------------------------------------------------------------------------
// JSON Schema builders
// -----------------------------------------------------------------------------

// buildToolParamsSchema builds a function-tool parameter schema. Parameters with
// a binding are stripped (host-supplied). required lists only required params.
// additionalProperties:false is emitted only in strict mode.
func buildToolParamsSchema(params []map[string]interface{}, strict bool, bindings map[string]interface{}) map[string]interface{} {
	props := map[string]interface{}{}
	required := []interface{}{}
	for _, p := range params {
		name, _ := p["name"].(string)
		if bindings != nil {
			if _, bound := bindings[name]; bound {
				continue
			}
		}
		props[name] = toolProp(p)
		if req, _ := p["required"].(bool); req {
			required = append(required, name)
		}
	}
	schema := map[string]interface{}{"type": "object", "properties": props}
	if len(required) > 0 {
		schema["required"] = required
	}
	if strict {
		schema["additionalProperties"] = false
	}
	return schema
}

func toolProp(p map[string]interface{}) map[string]interface{} {
	kind, _ := p["kind"].(string)
	schema := map[string]interface{}{"type": jsonSchemaType(kind)}
	if kind == "array" {
		if items, ok := p["items"].(map[string]interface{}); ok {
			ik, _ := items["kind"].(string)
			schema["items"] = map[string]interface{}{"type": jsonSchemaType(ik)}
		}
	}
	return schema
}

// buildOutputSchema builds a strict structured-output object schema: every
// property is required, optional (not required:true) properties become nullable,
// and additionalProperties:false is always set.
func buildOutputSchema(outputs []map[string]interface{}) map[string]interface{} {
	props := map[string]interface{}{}
	required := []interface{}{}
	for _, o := range outputs {
		name, _ := o["name"].(string)
		props[name] = outputProp(o)
		required = append(required, name)
	}
	return map[string]interface{}{
		"type":                 "object",
		"properties":           props,
		"required":             required,
		"additionalProperties": false,
	}
}

func outputProp(p map[string]interface{}) map[string]interface{} {
	kind, _ := p["kind"].(string)
	required, _ := p["required"].(bool)
	schema := map[string]interface{}{}
	switch kind {
	case "object":
		nested := wireMapSlice(p["properties"])
		nestedProps := map[string]interface{}{}
		nestedReq := []interface{}{}
		for _, np := range nested {
			n, _ := np["name"].(string)
			nestedProps[n] = outputProp(np)
			nestedReq = append(nestedReq, n)
		}
		schema["type"] = nullableType("object", required)
		schema["properties"] = nestedProps
		schema["required"] = nestedReq
		schema["additionalProperties"] = false
	case "array":
		schema["type"] = nullableType("array", required)
		if items, ok := p["items"].(map[string]interface{}); ok {
			ik, _ := items["kind"].(string)
			schema["items"] = map[string]interface{}{"type": jsonSchemaType(ik)}
		}
	default:
		schema["type"] = nullableType(jsonSchemaType(kind), required)
	}
	return schema
}

// nullableType returns the bare type when required, otherwise a [type, "null"]
// union (OpenAI strict-mode nullability for optional fields).
func nullableType(t string, required bool) interface{} {
	if required {
		return t
	}
	return []interface{}{t, "null"}
}

func jsonSchemaType(kind string) string {
	switch kind {
	case "string":
		return "string"
	case "integer":
		return "integer"
	case "float":
		return "number"
	case "boolean":
		return "boolean"
	case "array":
		return "array"
	case "object":
		return "object"
	default:
		return "string"
	}
}

// -----------------------------------------------------------------------------
// Shared helpers
// -----------------------------------------------------------------------------

func applyOpenAIOptions(body, options map[string]interface{}) {
	if len(options) == 0 {
		return
	}
	opts, err := LoadModelOptions(options, NewLoadContext())
	if err != nil {
		return
	}
	for k, v := range opts.ToWire("openai") {
		body[k] = v
	}
	// additionalProperties are spread directly into the request body.
	for k, v := range opts.AdditionalProperties {
		body[k] = v
	}
}

// applyResponsesOptions maps typed options through the "responses" wire map
// (which nests reasoningEffort under reasoning.effort, spec §7.4.2) and then
// deep-merges additionalProperties, filling only missing keys so typed values win.
func applyResponsesOptions(body, options map[string]interface{}) {
	if len(options) == 0 {
		return
	}
	opts, err := LoadModelOptions(options, NewLoadContext())
	if err != nil {
		return
	}
	for k, v := range opts.ToWire("responses") {
		body[k] = v
	}
	mergeMissing(body, opts.AdditionalProperties)
}

func mergeMissing(dst, src map[string]interface{}) {
	for k, v := range src {
		existing, ok := dst[k]
		if !ok {
			dst[k] = v
			continue
		}
		dm, dok := existing.(map[string]interface{})
		sm, sok := v.(map[string]interface{})
		if dok && sok {
			copied := make(map[string]interface{}, len(dm))
			for ck, cv := range dm {
				copied[ck] = cv
			}
			mergeMissing(copied, sm)
			dst[k] = copied
		}
	}
}

func audioFormat(mediaType interface{}) string {
	s, _ := mediaType.(string)
	s = strings.TrimPrefix(s, "audio/")
	if s == "mpeg" {
		return "mp3"
	}
	return s
}

func partsText(parts []map[string]interface{}) string {
	var b strings.Builder
	for _, p := range parts {
		if p["kind"] == "text" {
			if v, ok := p["value"].(string); ok {
				b.WriteString(v)
			}
		}
	}
	return b.String()
}

func wireMapSlice(v interface{}) []map[string]interface{} {
	arr, ok := v.([]interface{})
	if !ok {
		return nil
	}
	out := make([]map[string]interface{}, 0, len(arr))
	for _, item := range arr {
		if m, ok := item.(map[string]interface{}); ok {
			out = append(out, m)
		}
	}
	return out
}
