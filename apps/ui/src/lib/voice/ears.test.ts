import { describe, expect, it, vi } from "vitest";
import { CallError } from "./types";
import { ServerEars, type Mic } from "./ears";

const RATE = 48_000;
const FRAME = 960; // 20 ms

/** A microphone fed by the test. */
function setup(transcribe = vi.fn(async (_wav: ArrayBuffer, _signal: AbortSignal) => "bonjour")) {
  let push: (samples: Float32Array) => void = () => {};
  const mic = { rate: RATE, stop: vi.fn() };
  const open = vi.fn(async (onframe: (samples: Float32Array) => void): Promise<Mic> => {
    push = onframe;
    return mic;
  });
  const ears = new ServerEars({ open, transcribe });
  const events: string[] = [];
  const levels: number[] = [];
  const on = {
    level: (v: number) => void levels.push(v),
    speechStart: () => void events.push("start"),
    speechEnd: () => void events.push("end"),
    heard: (text: string) => void events.push(`heard:${text}`),
    failed: (problem: string, detail: string) => void events.push(`failed:${problem}:${detail}`),
  };
  let phase = 0;
  const sound = (level: number, ms: number) => {
    for (let t = 0; t < ms; t += 20) {
      push(Float32Array.from({ length: FRAME }, () => level * Math.SQRT2 * Math.sin((phase += 0.05))));
    }
  };
  const seconds = (i = 0) => (transcribe.mock.calls[i][0].byteLength - 44) / 32_000;
  return { ears, on, events, levels, sound, transcribe, mic, open, seconds };
}
const settled = () => new Promise((done) => setTimeout(done, 0));

describe("ServerEars", () => {
  it("sends each sentence once it is over", async () => {
    const { ears, on, events, levels, sound, transcribe, seconds } = setup();
    await ears.start(on);
    sound(0.003, 1000);
    expect(levels.length).toBeGreaterThan(5);
    expect(Math.max(...levels)).toBeLessThan(0.2);
    sound(0.15, 1500);
    expect(events).toEqual(["start"]);
    expect(Math.max(...levels)).toBeGreaterThan(0.3);
    expect(Math.max(...levels)).toBeLessThanOrEqual(1);
    sound(0.003, 1200);
    await settled();
    expect(events).toEqual(["start", "end", "heard:bonjour"]);
    expect(transcribe).toHaveBeenCalledTimes(1);
    // The beginning of the first word is there, and not the silence before it.
    expect(seconds()).toBeGreaterThan(1.6);
    expect(seconds()).toBeLessThan(2.9);
    // It goes on listening.
    sound(0.15, 800);
    sound(0.003, 1200);
    await settled();
    expect(events.slice(3)).toEqual(["start", "end", "heard:bonjour"]);
  });

  it("keeps the order of the sentences", async () => {
    const answers: ((text: string) => void)[] = [];
    const slow = vi.fn((_: ArrayBuffer, _s: AbortSignal) => new Promise<string>((done) => answers.push(done)));
    const { ears, on, events, sound } = setup(slow);
    await ears.start(on);
    sound(0.003, 500);
    for (let i = 0; i < 2; i++) {
      sound(0.15, 800);
      sound(0.003, 1200);
    }
    await settled();
    answers[1]?.("deux");
    await settled();
    answers[0]("un");
    await settled();
    answers[1]?.("deux");
    await settled();
    expect(events.filter((e) => e.startsWith("heard"))).toEqual(["heard:un", "heard:deux"]);
  });

  it("hears nothing while muted, and drops what was begun", async () => {
    const { ears, on, events, levels, sound, transcribe } = setup();
    await ears.start(on);
    sound(0.003, 500);
    sound(0.15, 600);
    ears.setMuted(true);
    levels.length = 0;
    sound(0.15, 600);
    sound(0.003, 1500);
    await settled();
    // What had started must not stay open: an empty text closes it.
    expect(events).toEqual(["start", "end", "heard:"]);
    expect(transcribe).not.toHaveBeenCalled();
    expect(levels.every((l) => l === 0)).toBe(true);
    ears.setMuted(false);
    sound(0.003, 300);
    sound(0.15, 800);
    sound(0.003, 1200);
    await settled();
    expect(events.at(-1)).toBe("heard:bonjour");
  });

  it("listens only while held, in hold to talk", async () => {
    const { ears, on, events, sound, transcribe, seconds } = setup();
    await ears.start(on);
    ears.setPtt(true);
    sound(0.15, 1000);
    sound(0.003, 1200);
    expect(events).toEqual([]);
    ears.press();
    expect(events).toEqual(["start"]);
    // A silence does not end it: only the finger does.
    sound(0.15, 500);
    sound(0.003, 1500);
    sound(0.15, 500);
    expect(events).toEqual(["start"]);
    ears.release();
    await settled();
    expect(events).toEqual(["start", "end", "heard:bonjour"]);
    expect(seconds()).toBeGreaterThan(2.3);
    // Touched by mistake: nothing is sent.
    ears.press();
    sound(0.003, 100);
    ears.release();
    await settled();
    expect(events.slice(3)).toEqual(["start", "end", "heard:"]);
    expect(transcribe).toHaveBeenCalledTimes(1);
  });

  it("tells what fails, and goes on listening", async () => {
    const broken = vi.fn(async (_: ArrayBuffer, _s: AbortSignal): Promise<string> => {
      throw new CallError("engine_broken", "out of memory");
    });
    const { ears, on, events, sound } = setup(broken);
    await ears.start(on);
    sound(0.003, 500);
    sound(0.15, 800);
    sound(0.003, 1200);
    await settled();
    expect(events).toEqual(["start", "end", "failed:engine_broken:out of memory"]);
    broken.mockResolvedValueOnce("ça va");
    sound(0.15, 800);
    sound(0.003, 1200);
    await settled();
    expect(events.at(-1)).toBe("heard:ça va");
  });

  it("says why the microphone does not open", async () => {
    const { ears, on, open } = setup();
    open.mockRejectedValueOnce(new DOMException("no", "NotAllowedError"));
    await expect(ears.start(on)).rejects.toMatchObject({ problem: "mic_denied" });
    open.mockRejectedValueOnce(new DOMException("none", "NotFoundError"));
    await expect(ears.start(on)).rejects.toMatchObject({ problem: "mic_denied" });
  });

  it("gives the microphone back, and says nothing more", async () => {
    let answer: (text: string) => void = () => {};
    let signal: AbortSignal | undefined;
    const slow = vi.fn((_: ArrayBuffer, s: AbortSignal) => {
      signal = s;
      return new Promise<string>((done) => (answer = done));
    });
    const { ears, on, events, sound, mic } = setup(slow);
    await ears.start(on);
    sound(0.003, 500);
    sound(0.15, 800);
    sound(0.003, 1200);
    ears.stop();
    expect(mic.stop).toHaveBeenCalledTimes(1);
    expect(signal?.aborted).toBe(true);
    answer("trop tard");
    await settled();
    sound(0.15, 800);
    expect(events).toEqual(["start", "end"]);
  });

  it("gives back a microphone that opens too late", async () => {
    const { ears, on, open, mic } = setup();
    let opened: (mic: Mic) => void = () => {};
    open.mockImplementationOnce(() => new Promise<Mic>((done) => (opened = done)));
    const start = ears.start(on).catch(() => {});
    ears.stop();
    opened(mic);
    await start;
    expect(mic.stop).toHaveBeenCalledTimes(1);
  });
});
