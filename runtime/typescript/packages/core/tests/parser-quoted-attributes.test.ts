import { describe, expect, it } from "vitest";
import { PromptyChatParser } from "../src/parsers/prompty.js";

describe("quoted role attribute values", () => {
  const parser = new PromptyChatParser();

  it("keeps commas inside quotes", async () => {
    const [message] = await parser.parse({} as never, 'user[name="Doe, John", id=7]:\nhi');
    expect(message.metadata).toEqual({ name: "Doe, John", id: 7 });
  });

  it("does not read quoted text as another attribute", async () => {
    const [message] = await parser.parse({} as never, 'user[name="a, pinned=true"]:\nhi');
    expect(message.metadata).toEqual({ name: "a, pinned=true" });
  });
});
