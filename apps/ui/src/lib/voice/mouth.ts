// Speaking. `ServerMouth`: the engine on the server, the speakers here.
import type { Mouth, MouthEvents } from "./types";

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
  constructor(private readonly deps: MouthDeps) {}
  start(_on: MouthEvents): void {
    void this.deps;
    throw new Error("lot C");
  }
  say(_sentence: string): void {}
  pause(): void {}
  resume(): void {}
  stop(): void {}
  close(): void {}
}
