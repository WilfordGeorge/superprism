import type { OpenAiCompatibleCredentialInfo } from "@/stores/claude-setup-store";

const AGENT_ID_PREFIX = "agent:";
const PROVIDER_KEY_PREFIX = "openai-compatible:";

/** A signed-in Codex or Antigravity login, shown in the same menu as API providers. */
export type AgentAccount = OpenAiCompatibleCredentialInfo;

export function isAgentId(id: string | null | undefined): boolean {
  return !!id?.startsWith(AGENT_ID_PREFIX);
}

/** Whether a chat's stored provider key belongs to an agent rather than an API key. */
export function isAgentProviderKey(key: string | null | undefined): boolean {
  return !!key?.startsWith(`${PROVIDER_KEY_PREFIX}${AGENT_ID_PREFIX}`);
}
