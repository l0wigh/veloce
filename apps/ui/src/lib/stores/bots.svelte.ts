// The bots of the server.
import type { Appearance } from "../proto/Appearance";
import type { BotDetails } from "../proto/BotDetails";
import type { BotSpec } from "../proto/BotSpec";
import type { RpcClient } from "../rpc/client";

export class BotStore {
  names = $state<string[]>([]);
  /** The bots the server leaves out, their file being damaged, and why. */
  broken = $state<Record<string, string>>({});
  loaded = $state(false);
  /** Drawn companions, by bot; a bot that is not here has the default one. */
  looks = $state<Record<string, Appearance>>({});
  /** What each bot is for ("Lead Dev"), by bot; absent when it has none. */
  roles = $state<Record<string, string>>({});
  /** The provider each bot runs on, unless its conversation chose another. */
  providers = $state<Record<string, string>>({});

  constructor(private readonly client: RpcClient) {
    client.onReady(() => void this.refresh().catch(() => {}));
  }

  async refresh() {
    this.names = await this.client.call("bot.list");
    this.broken = this.client.can("bot.broken") ? await this.client.call("bot.broken") : {};
    this.loaded = true;
    // The same on every device: it comes from the bot's file. A bot that
    // cannot be read keeps what it had.
    const found = await Promise.all(
      this.names.map((bot) => this.get(bot).then((d) => [bot, d.spec] as const, () => null)),
    );
    const looks: Record<string, Appearance> = {};
    const roles: Record<string, string> = {};
    const providers: Record<string, string> = {};
    for (const [i, one] of found.entries()) {
      const name = this.names[i];
      const look = one ? one[1].appearance : this.looks[name];
      if (look) looks[name] = look;
      const role = one ? one[1].role : this.roles[name];
      if (role) roles[name] = role;
      const provider = one ? one[1].provider : this.providers[name];
      if (provider) providers[name] = provider;
    }
    this.looks = looks;
    this.roles = roles;
    this.providers = providers;
  }

  async get(bot: string): Promise<BotDetails> {
    const details: BotDetails = await this.client.call("bot.get", { bot });
    this.#remember(bot, details);
    return details;
  }

  #remember(bot: string, details: BotDetails) {
    const { [bot]: _, ...others } = this.looks;
    this.looks = details.spec.appearance ? { ...others, [bot]: details.spec.appearance } : others;
    const { [bot]: __, ...rest } = this.roles;
    this.roles = details.spec.role ? { ...rest, [bot]: details.spec.role } : rest;
    this.providers = { ...this.providers, [bot]: details.spec.provider };
  }

  async create(spec: BotSpec, personaText?: string) {
    const details: BotDetails = await this.client.call("bot.create", { spec, persona_text: personaText });
    this.#remember(spec.name, details);
    await this.refresh();
    return details;
  }

  /** `base`: the bot as it was read; what is the same in `spec` is not a change. */
  async update(spec: BotSpec, personaText?: string, base?: BotDetails) {
    const details: BotDetails = await this.client.call("bot.update", {
      spec,
      persona_text: personaText,
      base: base?.spec,
      base_persona_text: base?.persona_text,
    });
    this.#remember(spec.name, details);
    return details;
  }

  async remove(bot: string, data: boolean) {
    await this.client.call("bot.delete", { bot, data });
    await this.refresh();
  }

  clear() {
    this.names = [];
    this.broken = {};
    this.looks = {};
    this.roles = {};
    this.providers = {};
    this.loaded = false;
  }
}
