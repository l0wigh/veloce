// Where the first-run assistant stands on this device. The step is in the
// address (/setup, /setup/choose…): the back button of the browser works.
// Kept in the browser, without any key nor code.
import type { Appearance } from "../../lib/proto/Appearance";
import type { Profile } from "../../lib/proto/Profile";
import { router } from "../../lib/router/router.svelte";

export const STEPS = ["choose", "connect", "bot"] as const;
export type Step = (typeof STEPS)[number];

/** `none`: never opened here (an install from before the assistant included). */
export type Status = "none" | "started" | "left" | "done";

/** What was typed about the first bot, kept while going back and forth. */
export interface Draft {
  name: string;
  /** Id of the ready-made personality; empty once the text is changed by hand. */
  profile: string;
  persona: string;
  model: string;
  policy: Profile;
  appearance?: Appearance;
}

export interface Saved {
  status: Status;
  /** The furthest step to resume from. */
  step: Step;
  /** Name of the chosen provider in `config.toml`; empty: none. */
  provider: string;
  draft: Partial<Draft>;
  /** The first bot and its first conversation, once created. */
  bot: string;
  conversation: number | null;
  /** The explanation of the first permission was read. */
  permissionSeen: boolean;
  /** The card "Finish the installation" was put away. */
  cardHidden: boolean;
  /** Items of that card that only this device can remember. */
  cardDone: string[];
  /** Set: the assistant only gives another AI to `bot`, then returns to `conversation`. */
  changing: boolean;
}

export const EMPTY: Saved = {
  status: "none",
  step: "choose",
  provider: "",
  draft: {},
  bot: "",
  conversation: null,
  permissionSeen: false,
  cardHidden: false,
  cardDone: [],
  changing: false,
};

const KEY = "veloce.setup";

const isStep = (value: unknown): value is Step => STEPS.includes(value as Step);

/** What was stored, each field checked: anything unreadable takes its default. */
export function parse(raw: string | null): Saved {
  let found: Record<string, unknown> = {};
  try {
    const value: unknown = JSON.parse(raw ?? "{}");
    if (value && typeof value === "object") found = value as Record<string, unknown>;
  } catch {
    // Unreadable: as if nothing was stored.
  }
  const text = (key: string) => (typeof found[key] === "string" ? (found[key] as string) : "");
  const statuses: unknown[] = ["none", "started", "left", "done"];
  return {
    status: statuses.includes(found.status) ? (found.status as Status) : "none",
    step: isStep(found.step) ? found.step : "choose",
    provider: text("provider"),
    draft: found.draft && typeof found.draft === "object" ? (found.draft as Partial<Draft>) : {},
    bot: text("bot"),
    conversation: typeof found.conversation === "number" ? found.conversation : null,
    permissionSeen: found.permissionSeen === true,
    cardHidden: found.cardHidden === true,
    cardDone: Array.isArray(found.cardDone)
      ? found.cardDone.filter((v): v is string => typeof v === "string")
      : [],
    changing: found.changing === true,
  };
}

/** The step really shown: `connect` and `bot` need a provider. */
export function reachable(step: string | undefined, saved: Saved): Step | "welcome" {
  if (!isStep(step)) return "welcome";
  return step !== "choose" && !saved.provider ? "choose" : step;
}

function read(): string | null {
  try {
    return localStorage.getItem(KEY);
  } catch {
    return null;
  }
}

export class Flow {
  #saved = $state.raw<Saved>(parse(read()));

  constructor() {
    if (typeof window === "undefined") return;
    // Another tab moved on: never written over with what this one remembers.
    window.addEventListener("storage", (e) => {
      if (e.key === KEY || e.key === null) this.#saved = parse(read());
    });
  }

  get saved(): Saved {
    return this.#saved;
  }

  set(change: Partial<Saved>) {
    this.#saved = { ...this.#saved, ...change };
    try {
      localStorage.setItem(KEY, JSON.stringify(this.#saved));
    } catch {
      // Private browsing: kept as long as the page.
    }
  }

  draft(change: Partial<Draft>) {
    this.set({ draft: { ...this.#saved.draft, ...change } });
  }

  go(step: Step | "welcome") {
    if (step === "welcome") return this.#saved.changing ? this.back() : router.navigate("/setup");
    // Changing the AI of a bot is not a first run under way.
    this.set(this.#saved.changing ? { step } : { step, status: "started" });
    router.navigate(`/setup/${step}`);
  }

  /** Another provider: what was picked for the one before is worth nothing. */
  choose(provider: string) {
    if (provider !== this.#saved.provider) this.draft({ model: "" });
    this.set({ provider });
    this.go("connect");
  }

  restart() {
    this.set({ step: "choose", provider: "", draft: {}, changing: false });
    this.go("choose");
  }

  /** "Later": the home screen then offers to resume. */
  leave() {
    if (this.#saved.changing) return this.back();
    this.set({ status: "left" });
    router.navigate("/");
  }

  /** The first bot exists, with its first conversation. */
  finish(bot: string, conversation: number) {
    this.set({ status: "done", bot, conversation, draft: {}, changing: false });
    router.navigate(`/c/${conversation}`, { replace: true });
  }

  /** From the first conversation, whose model does not answer. */
  change(bot: string, conversation: number) {
    this.set({ bot, conversation, changing: true, provider: "", draft: {} });
    this.go("choose");
  }

  /** The end of `change`, done or given up. */
  back() {
    this.set({ changing: false });
    router.navigate(this.#saved.conversation ? `/c/${this.#saved.conversation}` : "/", {
      replace: true,
    });
  }
}

export const flow = new Flow();
