import { describe, expect, it } from "vitest";
import { SpeechGate } from "./gate";

const STEP = 20;

/** Feeds a loudness for some time; the events, with their time from the start of the call. */
function feed(gate: SpeechGate, level: number, ms: number): [string, number][] {
  const events: [string, number][] = [];
  for (let t = STEP; t <= ms; t += STEP) {
    // A voice and a noise are never flat.
    const wave = level * (1 + 0.15 * Math.sin(t / 37));
    const event = gate.feed(wave, STEP);
    if (event) events.push([event, t]);
  }
  return events;
}

describe("SpeechGate", () => {
  it("hears a sentence, with its pauses, and its end", () => {
    const gate = new SpeechGate();
    expect(feed(gate, 0.004, 2000)).toEqual([]);
    const [[start, at], ...more] = feed(gate, 0.1, 900);
    expect(start).toBe("start");
    expect(at).toBeGreaterThanOrEqual(100);
    expect(at).toBeLessThanOrEqual(300);
    expect(more).toEqual([]);
    expect(feed(gate, 0.004, 400)).toEqual([]);
    expect(feed(gate, 0.08, 500)).toEqual([]);
    const ended = feed(gate, 0.004, 2000);
    expect(ended).toHaveLength(1);
    expect(ended[0][0]).toBe("end");
    expect(ended[0][1]).toBeGreaterThanOrEqual(600);
    expect(ended[0][1]).toBeLessThanOrEqual(900);
  });
  it("ignores a click", () => {
    const gate = new SpeechGate();
    feed(gate, 0.004, 1000);
    expect(feed(gate, 0.5, 60)).toEqual([]);
    expect(feed(gate, 0.004, 1000)).toEqual([]);
  });
  it("gets used to a noise, and still hears a voice over it", () => {
    const gate = new SpeechGate();
    feed(gate, 0.004, 500);
    // A fan starts: whatever it is taken for first, it ends up as silence.
    feed(gate, 0.03, 15_000);
    expect(feed(gate, 0.03, 5000)).toEqual([]);
    expect(feed(gate, 0.18, 600).map((e) => e[0])).toEqual(["start"]);
    expect(feed(gate, 0.03, 2000).map((e) => e[0])).toEqual(["end"]);
  });
  it("wants a louder voice while the bot speaks", () => {
    const gate = new SpeechGate();
    feed(gate, 0.004, 1000);
    gate.guarded = true;
    expect(feed(gate, 0.035, 1500)).toEqual([]);
    expect(feed(gate, 0.2, 800).map((e) => e[0])).toEqual(["start"]);
    feed(gate, 0.004, 2000);
    gate.guarded = false;
    expect(feed(gate, 0.035, 800).map((e) => e[0])).toEqual(["start"]);
  });
  it("ends a speech that never does", () => {
    const gate = new SpeechGate();
    feed(gate, 0.004, 1000);
    // A voice, louder and softer: not a steady noise.
    const events: string[] = [];
    for (let i = 0; i < 100; i++) {
      events.push(...feed(gate, 0.2, 700).map((e) => e[0]), ...feed(gate, 0.05, 200).map((e) => e[0]));
    }
    expect(events.slice(0, 2)).toEqual(["start", "end"]);
  });
  it("forgets what was under way when reset", () => {
    const gate = new SpeechGate();
    feed(gate, 0.004, 1000);
    feed(gate, 0.2, 500);
    gate.reset();
    expect(feed(gate, 0.004, 2000)).toEqual([]);
  });
});
