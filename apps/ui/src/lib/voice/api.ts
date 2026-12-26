// The two routes of the voice (docs/PROTOCOL.md). The device cookie travels by itself.
import type { Sound } from "./mouth";

/** `POST /api/voice/transcribe?language=…`, the body being a WAV: `{"text": "…"}`. */
export async function transcribe(_wav: ArrayBuffer, _language: string, _signal: AbortSignal): Promise<string> {
  throw new Error("lot C");
}

/** `POST /api/voice/speak`, `{"text": "…"}`: PCM as it is made, its rate in `X-Sample-Rate`. */
export async function speak(_text: string, _signal: AbortSignal): Promise<Sound> {
  throw new Error("lot C");
}
