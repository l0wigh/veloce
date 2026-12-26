// The microphone of the browser.
import type { Mic } from "./ears";
import { CallError } from "./types";

const message = (error: unknown) => (error instanceof Error || error instanceof DOMException ? error.message : String(error));

export async function openMic(onframe: (samples: Float32Array) => void): Promise<Mic> {
  // Missing without HTTPS, except on localhost.
  if (!navigator.mediaDevices?.getUserMedia) throw new CallError("mic_denied", "mediaDevices is unavailable");
  // Made before any wait, while the click still counts.
  const context = new AudioContext();
  let stream: MediaStream | undefined;
  const close = () => {
    stream?.getTracks().forEach((track) => track.stop());
    void context.close().catch(() => {});
  };
  try {
    stream = await navigator.mediaDevices.getUserMedia({
      audio: { echoCancellation: true, noiseSuppression: true, autoGainControl: true, channelCount: 1 },
    });
    // A file of its own: the Content-Security-Policy refuses `data:` and `blob:`.
    await context.audioWorklet.addModule(new URL("./capture.js", import.meta.url));
    const source = context.createMediaStreamSource(stream);
    const node = new AudioWorkletNode(context, "veloce-capture");
    node.port.onmessage = (event: MessageEvent<Float32Array>) => onframe(event.data);
    source.connect(node);
    // It writes nothing, but only a node that leads somewhere is run.
    node.connect(context.destination);
    void context.resume().catch(() => {});
    return {
      rate: context.sampleRate,
      stop() {
        node.port.onmessage = null;
        source.disconnect();
        node.disconnect();
        close();
      },
    };
  } catch (error) {
    close();
    throw new CallError("mic_denied", message(error));
  }
}
