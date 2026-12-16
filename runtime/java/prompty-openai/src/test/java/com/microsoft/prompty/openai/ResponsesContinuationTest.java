package com.microsoft.prompty.openai;

import static org.junit.jupiter.api.Assertions.assertEquals;

import com.microsoft.prompty.Messages;
import com.microsoft.prompty.model.Agent;
import com.microsoft.prompty.model.InvocationContextPortability;
import com.microsoft.prompty.model.LoadContext;
import com.microsoft.prompty.model.Message;
import com.microsoft.prompty.model.ModelInvocationContextSnapshot;
import com.microsoft.prompty.model.ModelInvocationRequest;
import com.microsoft.prompty.model.ModelInvocationResponse;
import com.microsoft.prompty.model.Role;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import org.junit.jupiter.api.Test;

/** A delegated Responses turn records its reply without replaying it on the next continuation. */
class ResponsesContinuationTest {

  private static Agent agent() {
    return Agent.load(
        Map.of(
            "name", "test",
            "kind", "prompt",
            "instructions", "test",
            "model", Map.of("id", "gpt-4", "provider", "openai", "apiType", "responses")),
        new LoadContext());
  }

  private static ModelInvocationRequest request(List<Message> messages) {
    ModelInvocationRequest request = new ModelInvocationRequest();
    request.context = new ModelInvocationContextSnapshot();
    request.context.messages = messages;
    return request;
  }

  @Test
  void delegatedResponseReturnsAssistantMessageAndSkipsItOnContinuation() {
    Agent agent = agent();
    List<Message> initial = List.of(Messages.user("Hello"));
    Map<String, Object> response =
        Map.of("object", "response", "id", "resp_text", "output_text", "Hi there");

    ModelInvocationResponse processed =
        new OpenAIProcessor().processWithContext(agent, response, request(initial));

    assertEquals(InvocationContextPortability.DELEGATED, processed.nextContextState.portability);
    assertEquals(1, processed.assistantMessages.size());
    assertEquals(Role.ASSISTANT, processed.assistantMessages.get(0).role);
    assertEquals("Hi there", Messages.text(processed.assistantMessages.get(0)));

    List<Message> next = new ArrayList<>(initial);
    next.addAll(processed.assistantMessages);
    next.add(Messages.user("Tell me more"));
    ModelInvocationRequest continuation = request(next);
    continuation.context.contextState = processed.nextContextState;

    Map<String, Object> args = new OpenAIExecutor().buildRequestArgs(agent, next, continuation);

    assertEquals("resp_text", args.get("previous_response_id"));
    assertEquals(List.of(Map.of("role", "user", "content", "Tell me more")), args.get("input"));
  }
}
