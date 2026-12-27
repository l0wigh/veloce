// What the "Bot rights" page knows and does.
import type { BotDetails } from "../../lib/proto/BotDetails";
import type { BotSpec } from "../../lib/proto/BotSpec";
import type { Tool } from "../bots/form";

export type Right = Tool | "create_bots";

export interface Api {
  get(bot: string): Promise<BotDetails>;
  /** `base`: the bot as it was read just before. */
  update(spec: BotSpec, base: BotDetails): Promise<BotDetails>;
}

/** `right` is `null` when the bot could not be read. */
export interface Failure {
  bot: string;
  right: Right | null;
  error: unknown;
}

const has = (spec: BotSpec, right: Right) =>
  right === "create_bots" ? spec.can_create_bots : spec.tools.includes(right);

/** The definition with this right changed, and nothing else. */
function withRight(spec: BotSpec, right: Right, on: boolean): BotSpec {
  if (right === "create_bots") return { ...spec, can_create_bots: on };
  const others = spec.tools.filter((tool) => tool !== right);
  return { ...spec, tools: on ? [...others, right] : others };
}

const key = (bot: string, right: Right) => `${bot} ${right}`;

export class Rights {
  /** `null`: could not be read. Absent: not read yet. */
  details = $state.raw<Record<string, BotDetails | null>>({});
  failures = $state.raw<Failure[]>([]);
  /** Clicks not saved yet: what a box shows meanwhile. */
  private wanted = $state.raw<Record<string, { on: boolean; turn: number }>>({});
  private turns = 0;
  private tail: Promise<unknown> = Promise.resolve();

  constructor(
    private readonly api: Api,
    private readonly failed: (failure: Failure) => void = () => {},
  ) {}

  /**
   * One call at a time, over all bots: two changes of a bot would lose one, and
   * the server reads every bot file, which it may be rewriting.
   */
  private queue(task: () => Promise<void>): Promise<void> {
    const run = this.tail.then(task);
    this.tail = run.catch(() => {});
    return run;
  }

  private keep(bot: string, details: BotDetails | null) {
    this.details = { ...this.details, [bot]: details };
  }

  private settle(bot: string, right: Right | null) {
    this.failures = this.failures.filter((f) => f.bot !== bot || f.right !== right);
  }

  private fail(failure: Failure) {
    this.settle(failure.bot, failure.right);
    this.failures = [...this.failures, failure];
    this.failed(failure);
  }

  dismiss(failure: Failure) {
    this.settle(failure.bot, failure.right);
  }

  async load(bots: string[]) {
    await Promise.all(
      bots.map((bot) =>
        this.queue(async () => {
          try {
            this.keep(bot, await this.api.get(bot));
            this.settle(bot, null);
          } catch (error) {
            this.keep(bot, null);
            this.fail({ bot, right: null, error });
          }
        }),
      ),
    );
  }

  allows(bot: string, right: Right): boolean {
    const spec = this.details[bot]?.spec;
    return this.wanted[key(bot, right)]?.on ?? (!!spec && has(spec, right));
  }

  /** A project's bot is read only, and a created bot creates none. */
  canSet(bot: string, right: Right): boolean {
    const details = this.details[bot];
    if (!details || details.project) return false;
    return right !== "create_bots" || !details.spec.parent;
  }

  /** The "All" box of a tool, over the bots that can change; `null`: none can. */
  all(bots: string[], right: Right): "on" | "off" | "mixed" | null {
    const open = bots.filter((bot) => this.canSet(bot, right));
    if (!open.length) return null;
    const on = open.filter((bot) => this.allows(bot, right)).length;
    return on === open.length ? "on" : on === 0 ? "off" : "mixed";
  }

  set(bot: string, right: Right, on: boolean): Promise<void> {
    if (!this.canSet(bot, right)) return Promise.resolve();
    const id = key(bot, right);
    const turn = ++this.turns;
    this.wanted = { ...this.wanted, [id]: { on, turn } };
    return this.queue(async () => {
      try {
        // Read again: the change applies to the bot as it is now.
        const now = await this.api.get(bot);
        this.keep(bot, now);
        if (has(now.spec, right) !== on) {
          this.keep(bot, await this.api.update(withRight(now.spec, right, on), now));
        }
        this.settle(bot, right);
      } catch (error) {
        this.fail({ bot, right, error });
        // The box shows what the bot has, if it can still be read.
        await this.api.get(bot).then(
          (now) => this.keep(bot, now),
          () => {},
        );
      } finally {
        // A later click on this box still has its say.
        if (this.wanted[id]?.turn === turn) {
          const { [id]: _, ...rest } = this.wanted;
          this.wanted = rest;
        }
      }
    });
  }

  /** One bot failing does not stop the others. */
  async setAll(bots: string[], right: Right, on: boolean) {
    await Promise.all(bots.map((bot) => this.set(bot, right, on)));
  }
}
