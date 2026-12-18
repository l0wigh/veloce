// The bots of the server.
import type { Appearance } from "../proto/Appearance";
import type { BotDetails } from "../proto/BotDetails";
import type { BotSpec } from "../proto/BotSpec";
import type { RpcClient } from "../rpc/client";

export class BotStore {
  names = $state<string[]>([]);
  loaded = $state(false);
  /** Drawn companions, by bot; a bot that is not here has the default one. */
  looks = $state<Record<string, Appearance>>({});

  constructor(private readonly client: RpcClient) {
    client.onReady(() => void this.refresh().catch(() => {}));
  }

  async refresh() {
    this.names = await this.client.call("bot.list");
    this.loaded = true;
    // The same on every device: it comes from the bot's file. A bot that
    // cannot be read keeps what it had.
    const found = await Promise.all(
      this.names.map((bot) => this.get(bot).then((d) => [bot, d.spec.appearance] as const, () => null)),
    );
    const looks: Record<string, Appearance> = {};
    for (const [i, one] of found.entries()) {
      const look = one ? one[1] : this.looks[this.names[i]];
      if (look) looks[this.names[i]] = look;
    }
    this.looks = looks;
  }

  async get(bot: string): Promise<BotDetails> {
    const details: BotDetails = await this.client.call("bot.get", { bot });
    this.#remember(bot, details);
    return details;
  }

  #remember(bot: string, details: BotDetails) {
    const { [bot]: _, ...others } = this.looks;
    this.looks = details.spec.appearance ? { ...others, [bot]: details.spec.appearance } : others;
  }

  async create(spec: BotSpec, personaText?: string) {
    const details: BotDetails = await this.client.call("bot.create", { spec, persona_text: personaText });
    this.#remember(spec.name, details);
    await this.refresh();
    return details;
  }

  async update(spec: BotSpec, personaText?: string) {
    const details: BotDetails = await this.client.call("bot.update", { spec, persona_text: personaText });
    this.#remember(spec.name, details);
    return details;
  }

  async remove(bot: string, data: boolean) {
    await this.client.call("bot.delete", { bot, data });
    await this.refresh();
  }

  clear() {
    this.names = [];
    this.looks = {};
    this.loaded = false;
  }
}
