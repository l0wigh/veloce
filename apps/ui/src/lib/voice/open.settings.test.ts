import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("./mic", () => ({ openMic: vi.fn() }));
vi.mock("./api", () => ({ transcribe: vi.fn(async () => "bonjour"), speak: vi.fn() }));

import type { VoicePackage } from "../proto/VoicePackage";
import type { VoiceStatus } from "../proto/VoiceStatus";
import { prefs } from "../stores/prefs.svelte";
import { openEars } from "./open";
import { openMic } from "./mic";

const RATE = 48_000;
const FRAME = 960;

function status(): VoiceStatus {
  return {
    input: { engine: "local" },
    output: { engine: "local" },
    packages: ["whisper", "pocket"].map((id) => ({
      package: id as VoicePackage,
      name: id,
      size: 1,
      install: { state: "installed" },
    })),
    voices: [],
  } as VoiceStatus;
}

const settled = () => new Promise((done) => setTimeout(done, 0));

describe("the settings of the microphone at each call", () => {
  let push: (samples: Float32Array) => void = () => {};
  let phase = 0;
  beforeEach(() => {
    prefs.voiceThreshold = 0.012;
    prefs.voiceSilence = 700;
    vi.mocked(openMic).mockImplementation(async (onframe) => {
      push = onframe;
      return { rate: RATE, stop: vi.fn() };
    });
  });
  afterEach(() => {
    prefs.voiceThreshold = 0.012;
    prefs.voiceSilence = 700;
  });

  const sound = (level: number, ms: number) => {
    for (let t = 0; t < ms; t += 20) {
      push(Float32Array.from({ length: FRAME }, () => level * Math.SQRT2 * Math.sin((phase += 0.05))));
    }
  };

  it("passes the threshold and the silence chosen to the gate", async () => {
    prefs.voiceThreshold = 0.06;
    prefs.voiceSilence = 1500;
    const events: string[] = [];
    const ears = openEars(status());
    await ears.start({
      level: () => {},
      speechStart: () => void events.push("start"),
      speechEnd: () => void events.push("end"),
      heard: () => {},
      failed: () => {},
    });
    sound(0.04, 1200);
    expect(events).toEqual([]);
    sound(0.12, 800);
    expect(events).toEqual(["start"]);
    sound(0.004, 1000);
    expect(events).toEqual(["start"]);
    sound(0.004, 900);
    expect(events.at(-1)).toBe("end");
    ears.stop();
    await settled();
  });

  it("reads them again for the next call", async () => {
    prefs.voiceThreshold = 0.06;
    const first: string[] = [];
    const one = openEars(status());
    await one.start({
      level: () => {},
      speechStart: () => void first.push("start"),
      speechEnd: () => {},
      heard: () => {},
      failed: () => {},
    });
    sound(0.04, 1200);
    expect(first).toEqual([]);
    one.stop();

    prefs.voiceThreshold = 0.02;
    const second: string[] = [];
    const two = openEars(status());
    await two.start({
      level: () => {},
      speechStart: () => void second.push("start"),
      speechEnd: () => {},
      heard: () => {},
      failed: () => {},
    });
    sound(0.04, 1000);
    expect(second).toEqual(["start"]);
    two.stop();
    await settled();
  });
});
