// The call: who speaks now, and what the bot's reply becomes.
import type { CallProblem, CallState, CallView, Ears, Mouth, PttState, Seen } from "./types";

export interface CallDeps {
  conversation: number;
  ears: Ears;
  mouth: Mouth;
  /** Sends what the human said. */
  send(text: string): Promise<void>;
  /** Stops the turn of the bot. */
  cancel(): Promise<void>;
  /** A message that did not leave, a turn that did not stop: shown elsewhere. */
  failed(error: unknown): void;
  /** Said when something is asked on the screen. */
  words: { permission: string; question: string };
  /** After `end`, once. */
  ended?(): void;
}

export class VoiceCall implements CallView {
  readonly conversation: number;
  state = $state<CallState>("connecting");
  problem = $state<CallProblem | null>(null);
  detail = $state("");
  seconds = $state(0);
  userLevel = $state(0);
  botLevel = $state(0);
  muted = $state(false);
  ptt = $state(false);
  pttState = $state<PttState>("idle");
  canInterrupt = $state(false);

  constructor(private readonly deps: CallDeps) {
    this.conversation = deps.conversation;
  }

  async start(): Promise<void> {
    void this.deps;
    throw new Error("lot C");
  }
  /** The conversation changed. Also called once before `start`. */
  follow(_seen: Seen): void {}
  toggleMute(): void {}
  interrupt(): void {}
  togglePtt(): void {}
  press(): void {}
  release(): void {}
  retry(): void {}
  end(): void {}
}
