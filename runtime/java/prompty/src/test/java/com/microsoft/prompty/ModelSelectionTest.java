package com.microsoft.prompty;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertThrows;
import static org.junit.jupiter.api.Assertions.assertTrue;

import com.microsoft.prompty.model.Agent;
import com.microsoft.prompty.model.LoadContext;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.logging.Handler;
import java.util.logging.LogRecord;
import java.util.logging.Logger;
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

  private static List<String> capture(Runnable action) {
    List<String> messages = new ArrayList<>();
    Logger logger = Logger.getLogger("com.microsoft.prompty");
    Handler handler =
        new Handler() {
          @Override
          public void publish(LogRecord record) {
            messages.add(record.getMessage());
          }

          @Override
          public void flush() {}

          @Override
          public void close() {}
        };
    logger.addHandler(handler);
    try {
      action.run();
    } finally {
      logger.removeHandler(handler);
    }
    return messages;
  }

  @Test
  void missingOpenAiEmbeddingIdWarnsWithTheDeprecationCode() {
    Agent agent = agent(Map.of("provider", "openai"));
    List<String> logged =
        capture(
            () ->
                assertEquals(
                    "text-embedding-ada-002",
                    ModelSelection.selectAndWarn(agent, "embedding", "openai").id()));
    assertEquals(1, logged.size());
    assertTrue(logged.get(0).contains("model_id_missing_embedding_default"), logged.get(0));
    assertTrue(logged.get(0).contains("2.3.0"), logged.get(0));
    assertTrue(logged.get(0).contains("model.id"), logged.get(0));
  }

  @Test
  void explicitIdsAreSentVerbatimWithoutWarning() {
    Agent agent = agent(Map.of("id", " my-embedding ", "provider", "openai"));
    List<String> logged =
        capture(
            () -> {
              ModelSelection.Selection selection =
                  ModelSelection.selectAndWarn(agent, "embedding", "openai");
              assertEquals(" my-embedding ", selection.id());
              assertNull(selection.warning());
            });
    assertTrue(logged.isEmpty(), logged.toString());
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
