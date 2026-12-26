import { describe, expect, it } from "vitest";
import { SpeechGate } from "./gate";

const STEP = 20;

/** Feeds a loudness for some time; the events, with their time from the start of the call. */
function feed(gate: SpeechGate, level: number, ms: number): [string, number][] {
  const events: [string, number][] = [];
  for (let t = STEP; t <= ms; t += STEP) {
    const wave = level * (1 + 0.15 * Math.sin(t / 37));
    const event = gate.feed(wave, STEP);
    if (event) events.push([event, t]);
  }
  return events;
}

describe("SpeechGate with the microphone settings", () => {
  it("keeps its old behaviour without settings", () => {
    const gate = new SpeechGate();
    feed(gate, 0.004, 1000);
    expect(feed(gate, 0.018, 1000).map((e) => e[0])).toEqual(["start"]);
    expect(feed(gate, 0.004, 1200).map((e) => e[0])).toEqual(["end"]);
  });

  it("ignores a noise under a higher threshold", () => {
    const gate = new SpeechGate({ threshold: 0.05 });
    feed(gate, 0.004, 1000);
    expect(feed(gate, 0.03, 1200)).toEqual([]);
    expect(feed(gate, 0.15, 800).map((e) => e[0])).toEqual(["start"]);
  });

  it("waits for a longer silence before sending", () => {
    const gate = new SpeechGate({ silence: 2000 });
    feed(gate, 0.004, 1000);
    expect(feed(gate, 0.1, 800).map((e) => e[0])).toEqual(["start"]);
    expect(feed(gate, 0.004, 1500)).toEqual([]);
    expect(feed(gate, 0.004, 1000).map((e) => e[0])).toEqual(["end"]);
  });

  it("raises the guarded threshold in proportion, and caps it", () => {
    const gate = new SpeechGate({ threshold: 0.05 });
    feed(gate, 0.004, 1000);
    gate.guarded = true;
    expect(feed(gate, 0.1, 300)).toEqual([]);
    expect(feed(gate, 0.4, 800).map((e) => e[0])).toEqual(["start"]);

    const loud = new SpeechGate({ threshold: 0.1 });
    feed(loud, 0.004, 1000);
    loud.guarded = true;
    expect(feed(loud, 0.4, 800).map((e) => e[0])).toEqual(["start"]);
  });

  it("never lowers the guarded threshold below its former value", () => {
    const gate = new SpeechGate({ threshold: 0.005 });
    feed(gate, 0.004, 1000);
    gate.guarded = true;
    expect(feed(gate, 0.035, 1200)).toEqual([]);
    expect(feed(gate, 0.2, 800).map((e) => e[0])).toEqual(["start"]);
  });

  it("uses the chosen threshold to end a sentence", () => {
    const gate = new SpeechGate({ threshold: 0.09 });
    feed(gate, 0.004, 1000);
    expect(feed(gate, 0.12, 800).map((e) => e[0])).toEqual(["start"]);
    // A noise under the chosen threshold must not keep the sentence open.
    expect(feed(gate, 0.05, 1200).map((e) => e[0])).toEqual(["end"]);
  });
});
