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
  /** "Hold to talk", as it was left at the last call. */
  ptt?: boolean;
  pttChanged?(on: boolean): void;
  /** "Reconnect" was asked: now, without waiting for the next try. */
  reconnect?(): void;
  /** After `end`, once. */
  ended?(): void;
}

/** A button held for less was only touched: the bot goes on speaking. */
const TOUCHED = 300;

/**
 * Without a new word for this long, a whole sentence is said. The bot may be
 * writing the call of a tool, long before the call is told.
 */
const PAUSED = 700;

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
  #loaded = 0;
  /** The conversation was loaded again, and the reply is not found in it yet. */
  #reloaded = false;
  /** The human said something that no reply followed yet. */
  #awaiting = false;
  #asked = "";
  #mouthOpen = false;
  #clock: ReturnType<typeof setInterval> | undefined;
  #ended = false;
  #holding: ReturnType<typeof setTimeout> | undefined;
  #pausing: ReturnType<typeof setTimeout> | undefined;

  constructor(private readonly deps: CallDeps) {
    this.conversation = deps.conversation;
    this.ptt = deps.ptt ?? false;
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
    this.#awaiting = false;
    this.deps.mouth.stop();
    if (working) this.deps.cancel().catch((error: unknown) => this.deps.failed(error));
  }

  togglePtt(): void {
    if (this.#ended) return;
    this.release();
    this.ptt = !this.ptt;
    this.pttState = "idle";
    this.deps.ears.setPtt(this.ptt);
    this.deps.pttChanged?.(this.ptt);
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
    if (!this.#connected) this.deps.reconnect?.();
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
    clearTimeout(this.#holding);
    clearTimeout(this.#pausing);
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
      clearTimeout(this.#holding);
      if (this.ptt) this.#holding = setTimeout(() => this.deps.mouth.pause(), TOUCHED);
      else this.deps.mouth.pause();
    },
    speechEnd: () => {
      if (this.#ended) return;
      clearTimeout(this.#holding);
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
      this.#awaiting = true;
      this.deps.send(text).catch((error: unknown) => {
        this.#sent = false;
        this.#awaiting = false;
        this.deps.failed(error);
      });
    },
    failed: (problem, detail) => {
      if (this.#ended) return;
      clearTimeout(this.#holding);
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
    if (seen.loaded !== this.#loaded) {
      this.#loaded = seen.loaded;
      this.#reloaded = !first;
    }
    if (!seen.connected) this.#sent = false;
    else if (!this.#connected && this.#trouble?.problem === "disconnected") this.#trouble = null;
    this.#connected = seen.connected;
    this.#running = seen.running;
    this.#tool = seen.tool || seen.waiting !== null;
    if (seen.running) this.#sent = false;

    const turn = seen.turn;
    const found = this.#reloaded && turn ? this.#find(seen, turn) : null;
    if (turn && found !== "later") {
      // Written before the call, or while nobody was there to hear it.
      const old = first || found === "old";
      let reply = this.#reply;
      if (reply && (found || reply.key !== turn.key)) {
        const same = found ? found === "same" : reply.text !== "" && !reply.done && turn.text.startsWith(reply.text);
        if (same) {
          reply.key = turn.key;
          // Another part of the same turn: the bot read what was said, and answers it.
          if (reply.silenced && !found) {
            this.#awaiting = false;
            reply.silenced = false;
            reply.text = turn.text;
            reply.cutter = new SentenceCutter();
          }
        } else reply = null;
      }
      if (!reply) {
        reply = { key: turn.key, text: "", done: false, silenced: false, cutter: new SentenceCutter() };
        this.#reply = reply;
        this.#sent = false;
        this.#awaiting = false;
      }
      this.#reloaded = false;
      if (turn.text.length > reply.text.length) {
        const sentences = reply.cutter.push(turn.text.slice(reply.text.length));
        reply.text = turn.text;
        clearTimeout(this.#pausing);
        if (!old) {
          this.#say(reply, sentences);
          const { cutter } = reply;
          this.#pausing = setTimeout(() => {
            // Another reply, or one that began anew.
            if (this.#reply?.cutter === cutter) this.#say(this.#reply, cutter.pause());
          }, PAUSED);
        }
      }
      // The text stops here for a while: what is left is said now. Not when only
      // a bot called on waits for the human: this one still writes.
      if ((turn.done && !reply.done) || (!old && seen.tool)) {
        const rest = reply.cutter.end();
        if (!old) this.#say(reply, rest);
      }
      reply.done = turn.done;
    }

    const asked = seen.waiting;
    if (asked && asked.id !== this.#asked) {
      this.#asked = asked.id;
      if (!first) this.deps.mouth.say(this.deps.words[asked.kind]);
    }
  }

  /**
   * What the last reply is, in a conversation loaded again: the one being
   * followed, a new one, or an old one that nobody waits for. `later`: the
   * history came, not yet the events of the running turn, which follow it.
   */
  #find(seen: Seen, turn: NonNullable<Seen["turn"]>): "same" | "new" | "old" | "later" {
    const known = this.#reply?.text ?? "";
    if (known && turn.text.startsWith(known)) return "same";
    if (turn.done ? seen.running : known.startsWith(turn.text)) return "later";
    // A reply cut short may be stored without its last words.
    if (turn.text && known.startsWith(turn.text)) return "same";
    return turn.done && !this.#awaiting ? "old" : "new";
  }

  #say(reply: Reply, sentences: string[]) {
    if (reply.silenced) return;
    for (const sentence of sentences) this.deps.mouth.say(sentence);
  }
}
