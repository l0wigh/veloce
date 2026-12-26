// When the human begins to speak, and when they are done, from the loudness alone.

/** Nothing softer is a voice. */
const QUIETEST = 0.012;
/** The same while the bot speaks. */
const GUARDED = 0.07;
/** The loudest a guarded threshold may become. */
const GUARD_MOST = 0.3;
/** Loud for this long: a voice, not a click. */
const ONSET = 160;
/** Silent for this long: the human is done. */
const HANGOVER = 700;
const LONGEST = 30_000;
/** The noise is the quietest moment of the last `BUCKETS` times `BUCKET` milliseconds. */
const BUCKET = 500;
const BUCKETS = 12;

export interface GateSettings {
  /** Minimum loudness that counts as a voice. */
  threshold?: number;
  /** Silence before a sentence is sent, in ms. */
  silence?: number;
}

export class SpeechGate {
  /** The bot speaks: only a clearly louder voice counts. */
  guarded = false;
  #threshold: number;
  #silence: number;
  #minima: number[] = [];
  #current = Infinity;
  #filled = 0;
  #speaking = false;
  #loud = 0;
  #silent = 0;
  #length = 0;

  constructor(settings: GateSettings = {}) {
    this.#threshold = settings.threshold ?? QUIETEST;
    this.#silence = settings.silence ?? HANGOVER;
  }

  /** `level`: loudness (root mean square, 0 to 1) of the last `ms` milliseconds. */
  feed(level: number, ms: number): "start" | "end" | null {
    const floor = this.#floor(level, ms);
    const threshold = Math.max(this.#threshold, floor * 2.5);
    if (!this.#speaking) {
      const guarded = Math.min(GUARD_MOST, Math.max(GUARDED, this.#threshold * (GUARDED / QUIETEST)));
      const wanted = this.guarded ? Math.max(this.#threshold, guarded, floor * 6) : threshold;
      this.#loud = level > wanted ? this.#loud + ms : Math.max(0, this.#loud - ms);
      if (this.#loud < ONSET) return null;
      this.#speaking = true;
      this.#silent = 0;
      this.#length = this.#loud;
      return "start";
    }
    this.#length += ms;
    this.#silent = level > threshold * 0.7 ? 0 : this.#silent + ms;
    if (this.#silent < this.#silence && this.#length < LONGEST) return null;
    this.reset();
    return "end";
  }

  /** Forgets the speech under way, not the noise around. */
  reset(): void {
    this.#speaking = false;
    this.#loud = this.#silent = this.#length = 0;
  }

  #floor(level: number, ms: number): number {
    this.#current = Math.min(this.#current, level);
    this.#filled += ms;
    const lowest = Math.min(this.#current, ...this.#minima);
    // Too little heard yet to tell a voice from the noise.
    const known = this.#minima.length >= BUCKETS - 1 ? lowest : Math.min(lowest, 0.01);
    if (this.#filled >= BUCKET) {
      this.#minima.push(this.#current);
      if (this.#minima.length >= BUCKETS) this.#minima.shift();
      this.#current = Infinity;
      this.#filled = 0;
    }
    return known;
  }
}
