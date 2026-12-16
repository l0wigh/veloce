// The models a conversation can be given, over its bot's.
import type { ProviderInfo } from "../proto/ProviderInfo";
import type { RpcClient } from "../rpc/client";

export interface ModelChoice {
  provider: string;
  model: string;
}

export interface ProviderModels {
  provider: string;
  models: string[];
}

/** A provider name has no space: the first one separates it from the model. */
export const toValue = (choice: ModelChoice | undefined) =>
  choice ? `${choice.provider} ${choice.model}` : "";

export function fromValue(value: string): ModelChoice | undefined {
  const at = value.indexOf(" ");
  if (at < 0) return undefined;
  return { provider: value.slice(0, at), model: value.slice(at + 1) };
}

/** What the configured providers offer; those that cannot answer are left out. */
export async function availableModels(client: RpcClient): Promise<ProviderModels[]> {
  const providers: ProviderInfo[] = await client.call("provider.list");
  const listed = await Promise.all(
    providers
      .filter((p) => !p.key_env || p.has_key)
      .map(async ({ name }) => ({
        provider: name,
        models: await client.call("provider.models", { provider: name }).catch(() => []),
      })),
  );
  return listed.filter((p) => p.models.length > 0);
}

/** The chosen model stays listed, even when its provider no longer offers it. */
export function withChosen(
  listed: ProviderModels[],
  chosen: ModelChoice | undefined,
): ProviderModels[] {
  if (!chosen) return listed;
  const { provider, model } = chosen;
  const found = listed.find((p) => p.provider === provider);
  if (!found) return [...listed, { provider, models: [model] }];
  if (found.models.includes(model)) return listed;
  return listed.map((p) => (p === found ? { provider, models: [model, ...p.models] } : p));
}
