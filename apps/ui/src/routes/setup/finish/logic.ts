// What the home screen shows of the first run, apart from how it looks.
import type { Support } from "../../../lib/push";
import { isLocalLink } from "../../pair/logic";
import type { Saved, Status } from "../flow.svelte";

/** No bot at all. A damaged one still exists: this is not a new install. */
export function hasNoBot(bots: {
  loaded: boolean;
  names: string[];
  broken: Record<string, string>;
}): boolean {
  return bots.loaded && bots.names.length === 0 && Object.keys(bots.broken).length === 0;
}

/** The assistant was opened here and not completed. */
export const unfinished = (status: Status) => status === "started" || status === "left";

/** The card only follows the assistant: never on an install from before it. */
export function cardWanted(saved: Saved, bots: Parameters<typeof hasNoBot>[0]): boolean {
  return saved.status === "done" && !saved.cardHidden && bots.loaded && !hasNoBot(bots);
}

/** An address another device can reach, securely. */
export function publicLink(url: string): boolean {
  return url.startsWith("https://") && !isLocalLink(url);
}

export interface Facts {
  /** What the server can do. */
  canPair: boolean;
  canPush: boolean;
  canVoice: boolean;
  /** `undefined`: not known (yet, or the call failed). */
  otherDevice?: boolean;
  publicAddress?: boolean;
  pushAvailable?: boolean;
  subscribed?: boolean;
  /** What this browser says. */
  installed: boolean;
  secure: boolean;
  support: Support;
  voiceSeen: boolean;
}

export type Id = "phone" | "install" | "push" | "voice";
export type Reason =
  | "need_public"
  | "need_secure"
  | "push_ios"
  | "push_unsupported"
  | "push_denied"
  | "push_unpaired";
export type Item =
  | { id: Id; state: "todo" | "done" }
  | { id: Id; state: "unavailable"; reason: Reason };

const todo = (id: Id, done?: boolean): Item => ({ id, state: done ? "done" : "todo" });
const unavailable = (id: Id, reason: Reason): Item => ({ id, state: "unavailable", reason });

function phone(f: Facts): Item {
  if (!f.otherDevice && f.publicAddress === false) return unavailable("phone", "need_public");
  return todo("phone", f.otherDevice);
}

function install(f: Facts): Item {
  if (!f.installed && !f.secure) return unavailable("install", "need_secure");
  return todo("install", f.installed);
}

function push(f: Facts): Item {
  if (f.support === "insecure") return unavailable("push", "need_secure");
  if (f.support !== "ok") return unavailable("push", `push_${f.support}`);
  if (f.pushAvailable === false) return unavailable("push", "push_unpaired");
  return todo("push", f.subscribed);
}

/** The lines of the card; what the server cannot do has none. */
export function items(f: Facts): Item[] {
  return [
    ...(f.canPair ? [phone(f)] : []),
    install(f),
    ...(f.canPush ? [push(f)] : []),
    ...(f.canVoice ? [todo("voice", f.voiceSeen)] : []),
  ];
}

export const doneCount = (list: Item[]) => list.filter((i) => i.state === "done").length;

/** Nothing left that can be done here: the card goes away. */
export const nothingLeft = (list: Item[]) => list.every((i) => i.state !== "todo");
