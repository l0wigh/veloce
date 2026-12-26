// @vitest-environment jsdom
import { beforeEach, describe, expect, it } from "vitest";
import { Prefs, VOICE_SILENCE, VOICE_THRESHOLD } from "./prefs.svelte";

beforeEach(() => localStorage.clear());

describe("voice preferences", () => {
  it("takes the defaults of the microphone", () => {
    const prefs = new Prefs();
    expect(prefs.voiceThreshold).toBe(VOICE_THRESHOLD.fallback);
    expect(prefs.voiceSilence).toBe(VOICE_SILENCE.fallback);
    expect(prefs.voicePtt).toBe(false);
  });

  it("falls back when a stored value cannot be read", () => {
    localStorage.setItem("veloce.voice-threshold", "pas un nombre");
    localStorage.setItem("veloce.voice-silence", "");
    localStorage.setItem("veloce.voice-ptt", "peut-être");
    const prefs = new Prefs();
    expect(prefs.voiceThreshold).toBe(VOICE_THRESHOLD.fallback);
    expect(prefs.voiceSilence).toBe(VOICE_SILENCE.fallback);
    expect(prefs.voicePtt).toBe(false);
  });

  it("keeps a stored value inside its bounds", () => {
    localStorage.setItem("veloce.voice-threshold", "0.9");
    localStorage.setItem("veloce.voice-silence", "20");
    let prefs = new Prefs();
    expect(prefs.voiceThreshold).toBe(VOICE_THRESHOLD.max);
    expect(prefs.voiceSilence).toBe(VOICE_SILENCE.min);
    localStorage.setItem("veloce.voice-threshold", "0.0001");
    localStorage.setItem("veloce.voice-silence", "99999");
    prefs = new Prefs();
    expect(prefs.voiceThreshold).toBe(VOICE_THRESHOLD.min);
    expect(prefs.voiceSilence).toBe(VOICE_SILENCE.max);
  });

  it("bounds what is set and remembers it on this device", () => {
    const prefs = new Prefs();
    prefs.voiceThreshold = 0.05;
    prefs.voiceSilence = 1200;
    prefs.voicePtt = true;
    expect(localStorage.getItem("veloce.voice-threshold")).toBe("0.05");
    expect(localStorage.getItem("veloce.voice-silence")).toBe("1200");
    expect(localStorage.getItem("veloce.voice-ptt")).toBe("1");
    const again = new Prefs();
    expect(again.voiceThreshold).toBe(0.05);
    expect(again.voiceSilence).toBe(1200);
    expect(again.voicePtt).toBe(true);

    prefs.voiceThreshold = -1;
    prefs.voiceSilence = 10;
    prefs.voiceThreshold = Number.NaN;
    prefs.voiceSilence = Number.POSITIVE_INFINITY;
    expect(prefs.voiceThreshold).toBe(VOICE_THRESHOLD.fallback);
    expect(prefs.voiceSilence).toBe(VOICE_SILENCE.fallback);
    prefs.voicePtt = false;
    expect(localStorage.getItem("veloce.voice-ptt")).toBe("0");
  });
});
