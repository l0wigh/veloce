// Listening. `ServerEars`: the microphone here, the engine on the server.
import type { Ears, EarsEvents } from "./types";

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

export class ServerEars implements Ears {
  constructor(private readonly deps: EarsDeps) {}
  async start(_on: EarsEvents): Promise<void> {
    void this.deps;
    throw new Error("lot C");
  }
  setMuted(_on: boolean): void {}
  setGuarded(_on: boolean): void {}
  setPtt(_on: boolean): void {}
  press(): void {}
  release(): void {}
  stop(): void {}
}
