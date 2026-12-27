// What the parts of a call know of each other.
import type { VoicePackage } from "../proto/VoicePackage";
import type { VoiceSide } from "../proto/VoiceSide";
import type { VoiceStatus } from "../proto/VoiceStatus";

export type CallState =
  | "connecting"
  /** The human may speak. */
  | "listening"
  | "user_speaking"
  | "transcribing"
  /** Sent: the bot has not spoken yet. */
  | "thinking"
  /** The bot runs a tool, or waits for a permission. */
  | "tool"
  | "bot_speaking"
  /** The microphone is off, and nothing else happens. */
  | "muted"
  | "error";

export type CallProblem =
  | "mic_denied"
  /** The engine chosen is not installed, or this browser has none. */
  | "no_engine"
  | "engine_broken"
  | "disconnected"
  /** Another call began, on another device or in another window. */
  | "elsewhere";

/** "Hold to talk": nothing, the button is held, what was said is on its way. */
export type PttState = "idle" | "held" | "sending";

/** All that the screen knows of a call. */
export interface CallView {
  readonly conversation: number;
  readonly state: CallState;
  readonly problem: CallProblem | null;
  /** What the engine said of `problem`, maybe empty. */
  readonly detail: string;
  /** Since the human could first speak. */
  readonly seconds: number;
  /** Loudness of now, from 0 to 1. */
  readonly userLevel: number;
  readonly botLevel: number;
  readonly muted: boolean;
  /** "Hold to talk" is on: the microphone only listens while held. */
  readonly ptt: boolean;
  readonly pttState: PttState;
  /** The bot speaks, thinks or works. */
  readonly canInterrupt: boolean;
  toggleMute(): void;
  /** Silences the bot and stops its turn. */
  interrupt(): void;
  togglePtt(): void;
  press(): void;
  release(): void;
  /** After a problem. */
  retry(): void;
  end(): void;
}

export class CallError extends Error {
  constructor(
    readonly problem: CallProblem,
    readonly detail = "",
  ) {
    super(detail || problem);
    this.name = "CallError";
  }
}

export interface EarsEvents {
  /** Loudness, from 0 to 1, several times per second. */
  level(value: number): void;
  /** The human speaks: not a click nor a cough. */
  speechStart(): void;
  /** The human is done; `heard` follows. */
  speechEnd(): void;
  /** What was said, trimmed; empty if nothing was understood. */
  heard(text: string): void;
  failed(problem: CallProblem, detail: string): void;
}

/** Listens: the microphone, and what makes a text of it. */
export interface Ears {
  /** Asks for the microphone. Rejects with a `CallError`. */
  start(on: EarsEvents): Promise<void>;
  setMuted(on: boolean): void;
  /** The bot speaks: its echo must not pass for the human. */
  setGuarded(on: boolean): void;
  setPtt(on: boolean): void;
  press(): void;
  release(): void;
  /** Gives the microphone back. No event follows. */
  stop(): void;
}

export interface MouthEvents {
  level(value: number): void;
  /** `true` at the first sound, `false` once all that was asked has been said. */
  speaking(on: boolean): void;
  failed(problem: CallProblem, detail: string): void;
}

/** Speaks: sentences, one after the other. */
export interface Mouth {
  start(on: MouthEvents): void;
  say(sentence: string): void;
  /** Holds the sound where it is; `resume` goes on from there. */
  pause(): void;
  resume(): void;
  /** Forgets all that was asked, the sound under way included. */
  stop(): void;
  /** For good. No event follows. */
  close(): void;
}

/** What the call sees of the conversation, at each change. */
export interface Seen {
  connected: boolean;
  /** Which loading of the conversation this comes from: the keys only hold within one. */
  loaded: number;
  running: boolean;
  /** The last reply of the bot: its text so far, without the tools. */
  turn: { key: string; text: string; done: boolean } | null;
  /** A tool runs now. */
  tool: boolean;
  /** Something is asked of the human, on the screen. */
  waiting: { id: string; kind: "permission" | "question" } | null;
}

/** What the page of the settings knows of the voice: `VoiceStore`, or a double. */
export interface VoiceControl {
  /** `null` until it is known. */
  readonly status: VoiceStatus | null;
  /** Why the last `load` failed; empty if it did not. */
  readonly failed: string;
  load(): Promise<void>;
  /** A side is given whole. */
  set(change: { input?: VoiceSide; output?: VoiceSide }): Promise<void>;
  install(id: VoicePackage): Promise<void>;
  remove(id: VoicePackage): Promise<void>;
  /** Says a sentence with `voice`, or the one chosen; done once it was heard. */
  sample(sentence: string, voice?: string): Promise<void>;
}
