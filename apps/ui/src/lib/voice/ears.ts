// Listening. `ServerEars`: the microphone here, the engine on the server.
import { SpeechGate, type GateSettings } from "./gate";
import { CallError, type Ears, type EarsEvents } from "./types";
import { encodeWav, loudness, resample } from "./wav";

/** An open microphone. */
export interface Mic {
  /** Samples per second. */
  readonly rate: number;
  stop(): void;
}

export interface EarsDeps {
  open(onframe: (samples: Float32Array) => void): Promise<Mic>;
  /** Rejects with a `CallError`. */
  transcribe(wav: ArrayBuffer, signal: AbortSignal): Promise<string>;
}

/** Kept before a speech is noticed: the 300 ms before it, and the time to notice it. */
const BEFORE = 460;
/** A button held for less was touched by mistake. */
const SHORTEST_HOLD = 300;

export class ServerEars implements Ears {
  private on: EarsEvents | null = null;
  private mic: Mic | null = null;
  private gate: SpeechGate;
  private muted = false;
  private ptt = false;
  private held = false;
  /** The last moments heard, while nobody speaks. */
  private ring: Float32Array[] = [];
  private speech: Float32Array[] | null = null;
  private abort = new AbortController();
  /** The texts are given in the order the sentences were said. */
  private order: Promise<void> = Promise.resolve();
  private run = 0;

  constructor(
    private readonly deps: EarsDeps,
    settings: GateSettings = {},
  ) {
    this.gate = new SpeechGate(settings);
  }

  async start(on: EarsEvents): Promise<void> {
    const run = ++this.run;
    this.on = on;
    this.abort = new AbortController();
    this.order = Promise.resolve();
    let mic: Mic;
    try {
      mic = await this.deps.open((samples) => {
        if (run === this.run) this.frame(samples);
      });
    } catch (error) {
      if (error instanceof CallError) throw error;
      throw new CallError("mic_denied", error instanceof Error || error instanceof DOMException ? error.message : String(error));
    }
    if (run !== this.run) mic.stop();
    else this.mic = mic;
  }

  setMuted(on: boolean): void {
    this.muted = on;
    if (!on) return;
    this.held = false;
    this.drop();
  }

  setGuarded(on: boolean): void {
    this.gate.guarded = on;
  }

  setPtt(on: boolean): void {
    if (on === this.ptt) return;
    this.ptt = on;
    this.held = false;
    this.drop();
  }

  press(): void {
    if (!this.mic || !this.ptt || this.held || this.muted) return;
    this.held = true;
    this.speech = [];
    this.on?.speechStart();
  }

  release(): void {
    if (!this.held) return;
    this.held = false;
    const length = this.speech?.reduce((n, s) => n + s.length, 0) ?? 0;
    if (length * 1000 < SHORTEST_HOLD * (this.mic?.rate ?? 0)) this.drop();
    else this.send();
  }

  stop(): void {
    this.run++;
    this.on = null;
    this.abort.abort();
    this.mic?.stop();
    this.mic = null;
    this.held = false;
    this.speech = null;
    this.ring = [];
    this.gate.reset();
  }

  private frame(samples: Float32Array) {
    if (!this.mic || !this.on) return;
    if (this.muted || (this.ptt && !this.held)) {
      this.on.level(0);
      return;
    }
    const level = loudness(samples);
    this.on.level(Math.min(1, level * 4));
    const copy = samples.slice();
    if (this.ptt) {
      this.speech?.push(copy);
      return;
    }
    const event = this.gate.feed(level, (samples.length * 1000) / this.mic.rate);
    if (this.speech) {
      this.speech.push(copy);
      if (event === "end") this.send();
      return;
    }
    this.ring.push(copy);
    let kept = this.ring.reduce((n, s) => n + s.length, 0);
    while (this.ring.length > 1 && kept - this.ring[0].length >= (BEFORE * this.mic.rate) / 1000) {
      kept -= this.ring.shift()!.length;
    }
    if (event !== "start") return;
    this.speech = this.ring;
    this.ring = [];
    this.on.speechStart();
  }

  /** Forgets the speech under way; an empty text closes what had started. */
  private drop() {
    this.ring = [];
    this.gate.reset();
    if (!this.speech) return;
    this.speech = null;
    this.on?.speechEnd();
    this.then(() => this.on?.heard(""));
  }

  private send() {
    const parts = this.speech;
    if (!parts || !this.mic) return;
    this.speech = null;
    const all = new Float32Array(parts.reduce((n, s) => n + s.length, 0));
    let at = 0;
    for (const part of parts) {
      all.set(part, at);
      at += part.length;
    }
    const wav = encodeWav(resample(all, this.mic.rate, 16_000));
    this.on?.speechEnd();
    const answer = this.deps.transcribe(wav, this.abort.signal).then(
      (text) => () => this.on?.heard(text.trim()),
      (error: unknown) => () => {
        if (error instanceof CallError) this.on?.failed(error.problem, error.detail);
        else this.on?.failed("engine_broken", error instanceof Error ? error.message : String(error));
      },
    );
    this.then(async () => (await answer)());
  }

  private then(step: () => void | Promise<void>) {
    const run = this.run;
    this.order = this.order.then(() => (run === this.run ? step() : undefined)).catch(() => {});
  }
}
