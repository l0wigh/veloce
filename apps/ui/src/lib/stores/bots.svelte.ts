// The bots of the server.
import type { BotDetails } from "../proto/BotDetails";
import type { BotSpec } from "../proto/BotSpec";
import type { RpcClient } from "../rpc/client";

export class BotStore {
  names = $state<string[]>([]);
  loaded = $state(false);

  constructor(private readonly client: RpcClient) {
    client.onReady(() => void this.refresh().catch(() => {}));
  }

  async refresh() {
    this.names = await this.client.call("bot.list");
    this.loaded = true;
  }

  get(bot: string): Promise<BotDetails> {
    return this.client.call("bot.get", { bot });
  }

  async create(spec: BotSpec, personaText?: string) {
    const details = await this.client.call("bot.create", { spec, persona_text: personaText });
    await this.refresh();
    return details;
  }

  update(spec: BotSpec, personaText?: string) {
    return this.client.call("bot.update", { spec, persona_text: personaText });
  }

  async remove(bot: string, data: boolean) {
    await this.client.call("bot.delete", { bot, data });
    await this.refresh();
  }

  clear() {
    this.names = [];
    this.loaded = false;
  }
}
