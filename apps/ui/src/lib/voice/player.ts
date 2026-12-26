// The speakers, through Web Audio: no audio element, no blob (Content-Security-Policy).
import type { Player } from "./mouth";
import { loudness } from "./wav";

/** Lead of the first piece, against gaps. */
const AHEAD = 0.06;
/**
 * The engines speak softly (Pocket TTS: -18 dBFS), and phones play a call lower
 * than music: the loud moments are held, then all is raised, by 7 dB in the end.
 */
const HELD = { threshold: -30, knee: 12, ratio: 4, attack: 0.003, release: 0.15 };
const RAISED = 1.9;

/** To be made in the click that starts the call, or the browser keeps it silent. */
export function openPlayer(): Player {
  const context = new AudioContext();
  void context.resume().catch(() => {});
  const analyser = context.createAnalyser();
  analyser.fftSize = 1024;
  const raised = context.createGain();
  raised.gain.value = RAISED;
  const held = new DynamicsCompressorNode(context, HELD);
  analyser.connect(held).connect(raised).connect(context.destination);
  const heard = new Float32Array(analyser.fftSize);
  const sources = new Set<AudioBufferSourceNode>();
  let next = 0;
  let drained = () => {};

  const clear = () => {
    for (const source of sources) {
      source.onended = null;
      source.stop();
      source.disconnect();
    }
    sources.clear();
    next = 0;
  };

  return {
    play(samples, rate) {
      const buffer = context.createBuffer(1, samples.length, rate);
      buffer.getChannelData(0).set(samples);
      const source = context.createBufferSource();
      source.buffer = buffer;
      source.connect(analyser);
      const at = next > context.currentTime ? next : context.currentTime + AHEAD;
      next = at + buffer.duration;
      sources.add(source);
      source.onended = () => {
        sources.delete(source);
        source.disconnect();
        if (!sources.size) drained();
      };
      source.start(at);
    },
    pause: () => void context.suspend().catch(() => {}),
    resume: () => void context.resume().catch(() => {}),
    clear,
    close() {
      clear();
      void context.close().catch(() => {});
    },
    level() {
      if (!sources.size || context.state !== "running") return 0;
      analyser.getFloatTimeDomainData(heard);
      return Math.min(1, loudness(heard) * 4);
    },
    ondrained: (fn) => void (drained = fn),
  };
}
