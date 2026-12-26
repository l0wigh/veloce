// Sound as numbers.

/** A WAV file, 16 kHz, mono, 16 bits. */
export function encodeWav(samples: Float32Array): ArrayBuffer {
  const buffer = new ArrayBuffer(44 + samples.length * 2);
  const view = new DataView(buffer);
  const text = (at: number, value: string) => {
    for (let i = 0; i < value.length; i++) view.setUint8(at + i, value.charCodeAt(i));
  };
  text(0, "RIFF");
  view.setUint32(4, 36 + samples.length * 2, true);
  text(8, "WAVEfmt ");
  view.setUint32(16, 16, true);
  view.setUint16(20, 1, true); // PCM
  view.setUint16(22, 1, true); // mono
  view.setUint32(24, 16_000, true);
  view.setUint32(28, 32_000, true);
  view.setUint16(32, 2, true);
  view.setUint16(34, 16, true);
  text(36, "data");
  view.setUint32(40, samples.length * 2, true);
  samples.forEach((sample, i) => {
    const held = Math.max(-1, Math.min(1, sample));
    view.setInt16(44 + i * 2, Math.round(held * (held < 0 ? 32768 : 32767)), true);
  });
  return buffer;
}

/** Low-pass filtered when going down. The same array if the rates are equal. */
export function resample(samples: Float32Array, from: number, to: number): Float32Array {
  if (from === to) return samples;
  const out = new Float32Array(Math.round((samples.length * to) / from));
  const step = from / to;
  // Windowed sinc, cut a little below the half of the lower rate.
  const cutoff = 0.9 * Math.min(1, to / from);
  const half = Math.ceil(16 * Math.max(1, step));
  for (let i = 0; i < out.length; i++) {
    const at = i * step;
    let sum = 0;
    let weights = 0;
    const last = Math.min(samples.length - 1, Math.floor(at) + half);
    for (let n = Math.max(0, Math.floor(at) - half + 1); n <= last; n++) {
      const x = Math.PI * (at - n);
      const sinc = x === 0 ? 1 : Math.sin(x * cutoff) / (x * cutoff);
      const weight = sinc * (0.5 + 0.5 * Math.cos(x / half));
      sum += samples[n] * weight;
      weights += weight;
    }
    out[i] = weights ? sum / weights : 0;
  }
  return out;
}

/** Root mean square. */
export function loudness(samples: Float32Array): number {
  let sum = 0;
  for (const sample of samples) sum += sample * sample;
  return samples.length ? Math.sqrt(sum / samples.length) : 0;
}
