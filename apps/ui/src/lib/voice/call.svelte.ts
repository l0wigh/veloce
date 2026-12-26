// The call: who speaks now, and what the bot's reply becomes.
import { untrack } from "svelte";
import { SentenceCutter } from "./sentences";
import {
  CallError,
  type CallProblem,
  type CallState,
  type CallView,
  type Ears,
  type EarsEvents,
  type Mouth,
  type MouthEvents,
  type PttState,
  type Seen,
} from "./types";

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

/** The reply being followed. */
interface Reply {
  key: string;
  text: string;
  done: boolean;
  /** Cut short by the human, or by a broken voice: no longer said. */
  silenced: boolean;
  cutter: SentenceCutter;
}

export class VoiceCall implements CallView {
  readonly conversation: number;

  // The facts, from which all that is shown is drawn.
  /** The microphone is open. */
  #ready = $state(false);
  /** The human speaks. */
  #hearing = $state(false);
  /** Speeches whose text has not come yet. */
  #transcribing = $state(0);
  /** A message left, and the server has not said yet that the bot works. */
  #sent = $state(false);
  #speaking = $state(false);
  #connected = $state(true);
  #running = $state(false);
  #tool = $state(false);
  #trouble = $state<{ problem: CallProblem; detail: string } | null>(null);

  readonly problem: CallProblem | null = $derived(this.#connected ? (this.#trouble?.problem ?? null) : "disconnected");
  readonly detail: string = $derived(this.#connected ? (this.#trouble?.detail ?? "") : "");
  seconds = $state(0);
  userLevel = $state(0);
  botLevel = $state(0);
  muted = $state(false);
  ptt = $state(false);
  pttState = $state<PttState>("idle");
  readonly canInterrupt: boolean = $derived(this.#speaking || this.#running || this.#sent);
  readonly state: CallState = $derived.by(() => {
    if (this.problem) return "error";
    if (!this.#ready) return "connecting";
    if (this.#hearing) return "user_speaking";
    if (this.#transcribing) return "transcribing";
    if (this.#speaking) return "bot_speaking";
    if (this.#running && this.#tool) return "tool";
    if (this.#running || this.#sent) return "thinking";
    return this.muted ? "muted" : "listening";
  });

  #reply: Reply | null = null;
  #followed = false;
  /** The connection was lost: the reply may come back under another key. */
  #reloaded = false;
  #asked = "";
  #mouthOpen = false;
  #clock: ReturnType<typeof setInterval> | undefined;
  #ended = false;

  constructor(private readonly deps: CallDeps) {
    this.conversation = deps.conversation;
  }

  /** To be called in the click: the sound is opened before any wait. */
  async start(): Promise<void> {
    if (this.#ended) return;
    this.#trouble = null;
    try {
      if (!this.#mouthOpen) {
        this.deps.mouth.start(this.#voice);
        this.#mouthOpen = true;
      }
      await this.deps.ears.start(this.#hear);
    } catch (error) {
      if (this.#ended) return;
      this.#trouble =
        error instanceof CallError
          ? { problem: error.problem, detail: error.detail }
          : { problem: "engine_broken", detail: error instanceof Error ? error.message : String(error) };
      return;
    }
    if (this.#ended) return this.deps.ears.stop();
    this.#ready = true;
    this.deps.ears.setMuted(this.muted);
    this.deps.ears.setPtt(this.ptt);
    this.#clock ??= setInterval(() => this.seconds++, 1000);
  }

  /** The conversation changed. Also called once before `start`. */
  follow(seen: Seen): void {
    // May be called from an effect: what is read here must not run it again.
    untrack(() => this.#follow(seen));
  }

  toggleMute(): void {
    if (this.#ended) return;
    this.muted = !this.muted;
    if (this.muted) {
      this.userLevel = 0;
      this.pttState = "idle";
    }
    this.deps.ears.setMuted(this.muted);
  }

  interrupt(): void {
    if (this.#ended || !this.canInterrupt) return;
    const working = this.#running || this.#sent;
    this.#silence();
    this.#sent = false;
    this.deps.mouth.stop();
    if (working) this.deps.cancel().catch((error: unknown) => this.deps.failed(error));
  }

  togglePtt(): void {
    if (this.#ended) return;
    this.release();
    this.ptt = !this.ptt;
    this.pttState = "idle";
    this.deps.ears.setPtt(this.ptt);
  }

  press(): void {
    if (this.#ended || !this.ptt || this.muted || this.pttState === "held") return;
    this.pttState = "held";
    this.deps.ears.press();
  }

  release(): void {
    if (this.#ended || this.pttState !== "held") return;
    this.pttState = "sending";
    this.deps.ears.release();
  }

  retry(): void {
    if (this.#ended) return;
    if (!this.#ready || this.#trouble?.problem === "mic_denied") {
      if (this.#ready) this.deps.ears.stop();
      this.#ready = false;
      void this.start();
    } else {
      this.#trouble = null;
    }
  }

  end(): void {
    if (this.#ended) return;
    this.#ended = true;
    clearInterval(this.#clock);
    this.deps.ears.stop();
    this.deps.mouth.close();
    this.deps.ended?.();
  }

  readonly #hear: EarsEvents = {
    level: (value) => {
      if (!this.#ended) this.userLevel = value;
    },
    speechStart: () => {
      if (this.#ended) return;
      this.#hearing = true;
      // Speaking again is trying again.
      this.#trouble = null;
      this.deps.mouth.pause();
    },
    speechEnd: () => {
      if (this.#ended) return;
      this.#hearing = false;
      this.#transcribing++;
    },
    heard: (text) => {
      if (this.#ended) return;
      this.#heard();
      if (!text) {
        // Only a noise: the bot goes on where it was.
        if (!this.#hearing && !this.#transcribing) this.deps.mouth.resume();
        return;
      }
      this.#silence();
      this.deps.mouth.stop();
      if (this.#hearing) this.deps.mouth.pause();
      this.#sent = true;
      this.deps.send(text).catch((error: unknown) => {
        this.#sent = false;
        this.deps.failed(error);
      });
    },
    failed: (problem, detail) => {
      if (this.#ended) return;
      this.#hearing = false;
      this.#heard();
      this.#trouble = { problem, detail };
      this.deps.mouth.resume();
    },
  };

  readonly #voice: MouthEvents = {
    level: (value) => {
      if (!this.#ended) this.botLevel = value;
    },
    speaking: (on) => {
      if (this.#ended) return;
      this.#speaking = on;
      if (!on) this.botLevel = 0;
      this.deps.ears.setGuarded(on);
    },
    failed: (problem, detail) => {
      if (this.#ended) return;
      this.#silence();
      this.#trouble = { problem, detail };
    },
  };

  #heard() {
    this.#transcribing = Math.max(0, this.#transcribing - 1);
    if (this.pttState === "sending") this.pttState = "idle";
  }

  #silence() {
    if (this.#reply) this.#reply.silenced = true;
  }

  #follow(seen: Seen) {
    if (this.#ended) return;
    // What was there before the call is not read out.
    const first = !this.#followed;
    this.#followed = true;
    if (!seen.connected) {
      this.#reloaded = true;
      this.#sent = false;
    } else if (!this.#connected && this.#trouble?.problem === "disconnected") {
      this.#trouble = null;
    }
    this.#connected = seen.connected;
    this.#running = seen.running;
    this.#tool = seen.tool || seen.waiting !== null;
    if (seen.running) this.#sent = false;

    const turn = seen.turn;
    if (turn) {
      let reply = this.#reply;
      if (reply && reply.key !== turn.key) {
        const same = reply.text !== "" && (!reply.done || this.#reloaded) && turn.text.startsWith(reply.text);
        if (same) reply.key = turn.key;
        else reply = null;
      }
      if (!reply) {
        reply = { key: turn.key, text: "", done: false, silenced: false, cutter: new SentenceCutter() };
        this.#reply = reply;
        this.#sent = false;
      }
      this.#reloaded = false;
      if (turn.text.length > reply.text.length) {
        const sentences = reply.cutter.push(turn.text.slice(reply.text.length));
        reply.text = turn.text;
        if (!first) this.#say(reply, sentences);
      }
      // The text stops here for a while: what is left is said now.
      if ((turn.done && !reply.done) || (!first && this.#tool)) {
        const rest = reply.cutter.end();
        if (!first) this.#say(reply, rest);
      }
      reply.done = turn.done;
    }

    const asked = seen.waiting;
    if (asked && asked.id !== this.#asked) {
      this.#asked = asked.id;
      if (!first) this.deps.mouth.say(this.deps.words[asked.kind]);
    }
  }

  #say(reply: Reply, sentences: string[]) {
    if (reply.silenced) return;
    for (const sentence of sentences) this.deps.mouth.say(sentence);
  }
}
