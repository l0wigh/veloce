// The ears and the mouth that the browser has of its own.
import { CallError, type Ears, type EarsEvents, type Mouth, type MouthEvents } from "./types";

interface Result {
  readonly isFinal: boolean;
  readonly [index: number]: { transcript: string };
}

/** The part of `SpeechRecognition` used here; TypeScript does not know it. */
interface Recognition {
  lang: string;
  continuous: boolean;
  interimResults: boolean;
  onresult: ((event: { resultIndex: number; results: ArrayLike<Result> }) => void) | null;
  onspeechstart: (() => void) | null;
  onend: (() => void) | null;
  onerror: ((event: { error: string }) => void) | null;
  start(): void;
  stop(): void;
  abort(): void;
}

function recognizer(): (new () => Recognition) | undefined {
  const scope = globalThis as { SpeechRecognition?: new () => Recognition; webkitSpeechRecognition?: new () => Recognition };
  return scope.SpeechRecognition ?? scope.webkitSpeechRecognition;
}

export const canListen = () => recognizer() !== undefined;
export const canSpeak = () => typeof speechSynthesis !== "undefined" && typeof SpeechSynthesisUtterance !== "undefined";

/** Browsers end a recognition by themselves: it is started again after this. */
const AGAIN = 250;

/**
 * It gives no loudness, and cannot tell an echo from a voice: it does not listen
 * while the bot speaks.
 */
export class BrowserEars implements Ears {
  private on: EarsEvents | null = null;
  private recognition: Recognition | null = null;
  private again: ReturnType<typeof setTimeout> | undefined;
  private muted = false;
  private guarded = false;
  private ptt = false;
  private held = false;
  /** Something is being said: `speechStart` was told, not yet its end. */
  private speaking = false;
  /** Refused: trying again would be refused again. */
  private dead = false;
  /** Gives the text of a button released, not yet told. */
  private owed: (() => void) | null = null;

  constructor(private readonly lang: string) {}

  async start(on: EarsEvents): Promise<void> {
    if (!recognizer()) throw new CallError("no_engine");
    this.on = on;
    this.dead = false;
    try {
      this.sync();
    } catch (error) {
      throw new CallError("mic_denied", error instanceof Error ? error.message : String(error));
    }
  }

  setMuted(on: boolean): void {
    this.muted = on;
    if (on) {
      this.held = false;
      this.close();
    }
    this.retry();
  }

  setGuarded(on: boolean): void {
    this.guarded = on;
    // A sentence under way is not cut.
    if (on && !this.ptt && !this.speaking) this.close();
    this.retry();
  }

  setPtt(on: boolean): void {
    if (on === this.ptt) return;
    this.ptt = on;
    this.held = false;
    this.close();
    this.retry();
  }

  press(): void {
    if (!this.on || !this.ptt || this.held || this.muted) return;
    this.close();
    this.held = true;
    this.owed = null;
    this.speaking = true;
    this.on.speechStart();
    this.retry();
  }

  release(): void {
    if (!this.held) return;
    this.held = false;
    this.speaking = false;
    this.on?.speechEnd();
    // The text follows, at the end of the recognition.
    if (this.recognition) this.recognition.stop();
    else this.pay();
  }

  stop(): void {
    this.on = null;
    this.speaking = this.held = false;
    this.close();
  }

  private retry() {
    try {
      this.sync();
    } catch {
      this.later();
    }
  }

  private later() {
    clearTimeout(this.again);
    this.again = setTimeout(() => this.retry(), AGAIN);
  }

  private wanted() {
    return this.on !== null && !this.dead && !this.muted && (this.ptt ? this.held : !this.guarded);
  }

  private sync() {
    const Made = recognizer();
    if (!Made || this.recognition || !this.wanted()) return;
    clearTimeout(this.again);
    const recognition = new Made();
    recognition.lang = this.lang;
    recognition.continuous = true;
    recognition.interimResults = true;
    const held: string[] = [];
    const ptt = this.ptt;
    if (ptt) this.owed = () => this.on?.heard(held.join(" ").trim());
    const begin = () => {
      if (ptt || this.speaking) return;
      this.speaking = true;
      this.on?.speechStart();
    };
    recognition.onspeechstart = begin;
    recognition.onresult = ({ resultIndex, results }) => {
      for (let i = resultIndex; i < results.length; i++) {
        const text = results[i][0].transcript.trim();
        if (text) begin();
        if (!results[i].isFinal) continue;
        if (ptt) held.push(text);
        else if (this.speaking) this.finish(text);
      }
    };
    recognition.onerror = ({ error }) => {
      if (error === "no-speech" || error === "aborted") return;
      if (error === "network") return this.on?.failed("disconnected", error);
      this.dead = true;
      const problem = ["not-allowed", "service-not-allowed", "audio-capture"].includes(error)
        ? "mic_denied"
        : error === "language-not-supported"
          ? "no_engine"
          : "engine_broken";
      this.on?.failed(problem, error);
    };
    recognition.onend = () => {
      if (this.recognition === recognition) this.recognition = null;
      // Released: what was held is over.
      if (ptt && !this.held) this.pay();
      else if (!ptt && this.speaking) this.finish("");
      if (this.wanted() && !this.recognition) this.later();
    };
    recognition.start();
    this.recognition = recognition;
  }

  private pay() {
    const owed = this.owed;
    this.owed = null;
    if (owed) owed();
    else this.on?.heard("");
  }

  private finish(text: string) {
    this.speaking = false;
    this.on?.speechEnd();
    this.on?.heard(text);
  }

  /** Drops the recognition and what it had not yet said. */
  private close() {
    clearTimeout(this.again);
    const recognition = this.recognition;
    this.recognition = null;
    if (recognition) {
      recognition.onresult = recognition.onspeechstart = recognition.onend = recognition.onerror = null;
      recognition.abort();
    }
    // Released, and dropped before its end: what it had is given now.
    if (!this.held && this.owed) this.pay();
    this.owed = null;
    if (this.speaking) this.finish("");
  }
}

export class BrowserMouth implements Mouth {
  private on: MouthEvents | null = null;
  /** Kept until said: some browsers forget the events of a collected utterance. */
  private pending = new Set<SpeechSynthesisUtterance>();
  private speaking = false;
  private paused = false;

  constructor(
    private readonly lang: string,
    private readonly voice?: string,
  ) {}

  start(on: MouthEvents): void {
    this.on = on;
  }

  say(sentence: string): void {
    if (!this.on) return;
    const utterance = new SpeechSynthesisUtterance(sentence);
    utterance.lang = this.lang;
    const voice = this.voice && speechSynthesis.getVoices().find((v) => v.name === this.voice);
    if (voice) utterance.voice = voice;
    utterance.onstart = () => {
      if (!this.pending.has(utterance) || this.speaking) return;
      this.speaking = true;
      this.on?.speaking(true);
      // The browser gives no loudness.
      this.on?.level(0.5);
    };
    utterance.onend = () => {
      if (this.pending.delete(utterance) && !this.pending.size) this.quieten();
    };
    utterance.onerror = ({ error }) => {
      if (!this.pending.has(utterance) || error === "interrupted" || error === "canceled") return;
      this.stop();
      this.on?.failed("engine_broken", error);
    };
    this.pending.add(utterance);
    speechSynthesis.speak(utterance);
  }

  pause(): void {
    this.paused = true;
    speechSynthesis.pause();
  }

  resume(): void {
    if (!this.paused) return;
    this.paused = false;
    speechSynthesis.resume();
  }

  stop(): void {
    this.pending.clear();
    speechSynthesis.cancel();
    this.resume();
    this.quieten();
  }

  close(): void {
    this.on = null;
    this.stop();
  }

  private quieten() {
    if (!this.speaking) return;
    this.speaking = false;
    this.on?.speaking(false);
  }
}
