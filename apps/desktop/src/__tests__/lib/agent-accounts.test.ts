import { describe, expect, it } from "vitest";
import { isAgentId, isAgentProviderKey } from "@/lib/agent-accounts";
import {
  getProviderDisplayName,
  getProviderIconSrc,
} from "@/lib/provider-icons";

describe("agent accounts", () => {
  it("tells agents apart from API providers", () => {
    expect(isAgentId("agent:codex-2")).toBe(true);
    expect(isAgentId("qwen")).toBe(false);
    expect(isAgentProviderKey("openai-compatible:agent:codex")).toBe(true);
    expect(isAgentProviderKey("openai-compatible:qwen")).toBe(false);
    expect(isAgentProviderKey(null)).toBe(false);
  });

  it("keeps the account name even when the model names another provider", () => {
    const account = {
      label: "Antigravity",
      baseUrl: "agent:antigravity",
      model: "claude-opus-5-5-high",
    };
    expect(getProviderDisplayName(account)).toBe("Antigravity");
    expect(getProviderIconSrc(account)).toContain("gemini");
  });
});
