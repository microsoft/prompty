package com.microsoft.prompty;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertThrows;

import com.microsoft.prompty.model.Agent;
import com.microsoft.prompty.model.LoadContext;
import java.util.LinkedHashMap;
import java.util.Map;
import org.junit.jupiter.api.Test;

class ModelSelectionTest {

  private static Agent agent(Map<String, Object> model) {
    Map<String, Object> data = new LinkedHashMap<>();
    data.put("name", "selection-test");
    data.put("kind", "prompt");
    data.put("instructions", "test");
    data.put("model", model);
    return Agent.load(data, new LoadContext());
  }

  @Test
  void missingEmbeddingIdIsRequiredForOpenAi() {
    ModelIdRequiredException error =
        assertThrows(
            ModelIdRequiredException.class,
            () -> ModelSelection.select(agent(Map.of("provider", "openai")), "embedding", "openai"));
    assertEquals("model_id_required", error.kind());
    assertEquals("openai", error.provider());
    assertEquals("embedding", error.apiType());
  }

  @Test
  void explicitIdsAreSentVerbatim() {
    Agent agent = agent(Map.of("id", " my-embedding ", "provider", "openai"));
    assertEquals(" my-embedding ", ModelSelection.select(agent, "embedding", "openai"));
  }

  @Test
  void aBlankIdIsMissing() {
    ModelIdRequiredException error =
        assertThrows(
            ModelIdRequiredException.class,
            () -> ModelSelection.select(agent(Map.of("id", "   ", "provider", "azure")), "agent"));
    assertEquals("model_id_required", error.kind());
    assertEquals("azure", error.provider());
    assertEquals("agent", error.apiType());
    assertEquals(
        "model.id is required for provider 'azure' apiType 'agent'. Set model.id in the .prompty"
            + " frontmatter (for Azure OpenAI / Foundry, set it to the deployment name).",
        error.getMessage());
  }
}
