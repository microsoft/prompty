package com.microsoft.prompty;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertThrows;
import static org.junit.jupiter.api.Assertions.assertTrue;

import com.microsoft.prompty.model.Agent;
import com.microsoft.prompty.model.LoadContext;
import com.microsoft.prompty.model.Message;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import org.junit.jupiter.api.DisplayName;
import org.junit.jupiter.api.Test;
import org.junit.jupiter.params.ParameterizedTest;
import org.junit.jupiter.params.provider.ValueSource;

/** §9.10: only 408, 409, 429, 5xx, and status-less failures are retried. */
class LiveHttpStatusRetryTest {

  private static final class StatusExecutor implements Executor {
    private final int status;
    private int calls;

    StatusExecutor(int status) {
      this.status = status;
    }

    @Override
    public Object execute(Agent agent, List<Message> messages) {
      calls++;
      throw InvokerException.httpStatus(status, "test API error (HTTP " + status + "): rejected");
    }
  }

  private record Attempt(InvokerException failure, int calls) {}

  private static Attempt runWith(int status) {
    String provider = "httpstatustest_" + status;
    StatusExecutor executor = new StatusExecutor(status);
    Registry.registerExecutor(provider, executor);

    Map<String, Object> model = new LinkedHashMap<>();
    model.put("id", "test-model");
    model.put("provider", provider);
    Map<String, Object> data = new LinkedHashMap<>();
    data.put("kind", "prompt");
    data.put("name", "http_status_test");
    data.put("model", model);
    data.put("instructions", "system:\nYou are helpful.\n\nuser:\nHello.");
    data.put(
        "template", Map.of("format", Map.of("kind", "nunjucks"), "parser", Map.of("kind", "prompty")));
    Agent agent = Agent.load(data, new LoadContext());

    InvokerException thrown =
        assertThrows(
            InvokerException.class,
            () -> Pipeline.turn(agent, Map.of(), TurnOptions.builder().maxLlmRetries(3).build()));
    return new Attempt(thrown, executor.calls);
  }

  @ParameterizedTest
  @ValueSource(ints = {400, 401, 403, 404, 422})
  @DisplayName("a deterministic 4xx fails fast with the provider error intact")
  void nonRetryableStatusFailsFast(int status) {
    Attempt attempt = runWith(status);
    assertEquals(1, attempt.calls(), "a deterministic 4xx must not be retried");
    assertEquals(InvokerException.Kind.EXECUTE, attempt.failure().kind());
    assertEquals(status, attempt.failure().httpStatus());
    assertTrue(attempt.failure().getMessage().contains("HTTP " + status));
  }

  @ParameterizedTest
  @ValueSource(ints = {408, 409, 429, 500, 503})
  @DisplayName("a transient status is retried up to the attempt budget")
  void retryableStatusIsRetried(int status) {
    Attempt attempt = runWith(status);
    assertEquals(3, attempt.calls());
    assertEquals(InvokerException.Kind.EXECUTE_RETRY_EXHAUSTED, attempt.failure().kind());
  }

  @Test
  @DisplayName("failures without an HTTP status stay retryable")
  void statuslessFailureIsRetryable() {
    assertTrue(InvokerException.execute("connection reset").isRetryable());
    assertFalse(InvokerException.httpStatus(400, "bad").isRetryable());
  }
}
