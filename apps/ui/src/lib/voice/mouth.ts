// Speaking. `ServerMouth`: the engine on the server, the speakers here.
import { CallError, type Mouth, type MouthEvents } from "./types";

/** PCM, 16 bits little-endian, mono, cut anywhere. */
export interface Sound {
  rate: number;
  stream: ReadableStream<Uint8Array>;
}

/** The speakers: what is queued is played without a gap. */
export interface Player {
  play(samples: Float32Array, rate: number): void;
  pause(): void;
  resume(): void;
  /** Silence, at once; the queue is lost. */
  clear(): void;
  close(): void;
  /** Loudness of what is heard now, from 0 to 1. */
  level(): number;
  /** Called each time the queue runs dry. */
  ondrained(fn: () => void): void;
}

export interface MouthDeps {
  player(): Player;
  /** Rejects with a `CallError`. */
  speak(text: string, signal: AbortSignal): Promise<Sound>;
}

export class ServerMouth implements Mouth {
  private on: MouthEvents | null = null;
  private player: Player | null = null;
  private queue: string[] = [];
  private abort = new AbortController();
  /** Sentences are being asked and read. */
  private busy = false;
  private speaking = false;
  private paused = false;
  /** All that was given to the speakers has been played. */
  private dry = true;
  private meter: ReturnType<typeof setInterval> | undefined;

  constructor(private readonly deps: MouthDeps) {}

  start(on: MouthEvents): void {
    this.on = on;
    this.player = this.deps.player();
    this.player.ondrained(() => {
      this.dry = true;
      this.quieten();
    });
  }

  say(sentence: string): void {
    if (!this.player) return;
    this.queue.push(sentence);
    if (!this.busy) void this.pump();
  }

  pause(): void {
    if (!this.player) return;
    this.paused = true;
    this.player.pause();
  }

  resume(): void {
    if (!this.paused) return;
    this.paused = false;
    this.player?.resume();
  }

  stop(): void {
    this.abort.abort();
    this.abort = new AbortController();
    this.queue = [];
    this.busy = false;
    this.player?.clear();
    this.resume();
    this.dry = true;
    this.quieten();
  }

  close(): void {
    this.on = null;
    this.stop();
    this.player?.close();
    this.player = null;
  }

  /** One sound is made at a time, the next one while the last is heard. */
  private async pump() {
    const { signal } = this.abort;
    this.busy = true;
    try {
      while (!signal.aborted) {
        const sentence = this.queue.shift();
        if (sentence === undefined) break;
        await this.read(await this.deps.speak(sentence, signal), signal);
      }
    } catch (error) {
      if (signal.aborted) return;
      this.stop();
      if (error instanceof CallError) this.on?.failed(error.problem, error.detail);
      else this.on?.failed("engine_broken", error instanceof Error ? error.message : String(error));
      return;
    }
    // After a `stop`, `busy` belongs to another run.
    if (signal.aborted) return;
    this.busy = false;
    this.quieten();
  }

  private async read(sound: Sound, signal: AbortSignal) {
    const reader = sound.stream.getReader();
    const cancel = () => void reader.cancel().catch(() => {});
    if (signal.aborted) return cancel();
    signal.addEventListener("abort", cancel);
    // The first byte of a sample cut in two.
    let half: number | null = null;
    try {
      for (;;) {
        const { value, done } = await reader.read();
        if (done || signal.aborted) return;
        const bytes: Uint8Array<ArrayBuffer> = new Uint8Array(value.length + (half === null ? 0 : 1));
        if (half !== null) bytes[0] = half;
        bytes.set(value, bytes.length - value.length);
        half = bytes.length % 2 ? bytes[bytes.length - 1] : null;
        const view = new DataView(bytes.buffer);
        const samples = new Float32Array(Math.floor(bytes.length / 2));
        for (let i = 0; i < samples.length; i++) samples[i] = view.getInt16(i * 2, true) / 32768;
        if (samples.length) this.play(samples, sound.rate);
      }
    } finally {
      signal.removeEventListener("abort", cancel);
    }
  }

  private play(samples: Float32Array, rate: number) {
    this.dry = false;
    this.player?.play(samples, rate);
    if (this.speaking) return;
    this.speaking = true;
    this.meter = setInterval(() => this.on?.level(this.player?.level() ?? 0), 50);
    this.on?.speaking(true);
  }

  private quieten() {
    if (!this.speaking || this.busy || !this.dry) return;
    this.speaking = false;
    clearInterval(this.meter);
    this.on?.speaking(false);
  }
}
