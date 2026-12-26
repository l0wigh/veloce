// When the human begins to speak, and when they are done, from the loudness alone.

export class SpeechGate {
  /** The bot speaks: only a clearly louder voice counts. */
  guarded = false;
  /** `level`: loudness (root mean square, 0 to 1) of the last `ms` milliseconds. */
  feed(_level: number, _ms: number): "start" | "end" | null {
    throw new Error("lot C");
  }
  /** Forgets the speech under way, not the noise around. */
  reset(): void {}
}
