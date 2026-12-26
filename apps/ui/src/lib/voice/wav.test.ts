import { describe, expect, it } from "vitest";
import { encodeWav, loudness, resample } from "./wav";

describe("wav", () => {
  it("writes 16 kHz mono 16 bits", () => {
    const view = new DataView(encodeWav(new Float32Array([0, 1, -1, 0.5, 2, -2])));
    const text = (at: number, n: number) =>
      String.fromCharCode(...Array.from({ length: n }, (_, i) => view.getUint8(at + i)));
    expect(view.byteLength).toBe(44 + 12);
    expect([text(0, 4), text(8, 8), text(36, 4)]).toEqual(["RIFF", "WAVEfmt ", "data"]);
    expect(view.getUint32(4, true)).toBe(36 + 12);
    expect([view.getUint32(16, true), view.getUint16(20, true), view.getUint16(22, true)]).toEqual([16, 1, 1]);
    expect(view.getUint32(24, true)).toBe(16_000);
    expect(view.getUint32(28, true)).toBe(32_000);
    expect([view.getUint16(32, true), view.getUint16(34, true)]).toEqual([2, 16]);
    expect(view.getUint32(40, true)).toBe(12);
    const samples = Array.from({ length: 6 }, (_, i) => view.getInt16(44 + i * 2, true));
    expect(samples[0]).toBe(0);
    expect(samples[1]).toBe(32767);
    expect(samples[2]).toBeLessThanOrEqual(-32767);
    expect(Math.abs(samples[3] - 16384)).toBeLessThan(2);
    // Too loud: held, not wrapped around.
    expect(samples[4]).toBe(32767);
    expect(samples[5]).toBeLessThanOrEqual(-32767);
  });

  const tone = (hz: number, rate: number, seconds = 0.5) =>
    Float32Array.from({ length: rate * seconds }, (_, i) => Math.sin((2 * Math.PI * hz * i) / rate));

  it.each([48_000, 44_100])("brings %i Hz down to 16 kHz", (rate) => {
    const down = resample(tone(440, rate), rate, 16_000);
    expect(Math.abs(down.length - 8000)).toBeLessThan(5);
    expect(loudness(down)).toBeGreaterThan(0.65);
    // What 16 kHz cannot hold is taken out, not folded back into the voice.
    expect(loudness(resample(tone(11_000, rate), rate, 16_000))).toBeLessThan(0.12);
  });
  it("leaves 16 kHz as it is", () => {
    const samples = tone(440, 16_000);
    expect(resample(samples, 16_000, 16_000)).toEqual(samples);
  });
  it("measures loudness", () => {
    expect(loudness(new Float32Array(100))).toBe(0);
    expect(loudness(new Float32Array())).toBe(0);
    expect(loudness(new Float32Array(100).fill(-0.5))).toBeCloseTo(0.5);
  });
});
