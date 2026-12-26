// The two routes of the voice (docs/PROTOCOL.md). The device cookie travels by itself.
import type { Sound } from "./mouth";
import { CallError } from "./types";

/** An abort stays itself; anything else thrown by the network is a lost connection. */
function lost(error: unknown, signal: AbortSignal): unknown {
  if (signal.aborted || (error as { name?: string }).name === "AbortError") return error;
  return new CallError("disconnected", error instanceof Error ? error.message : String(error));
}

async function post(url: string, type: string, body: BodyInit, signal: AbortSignal): Promise<Response> {
  let response: Response;
  try {
    response = await fetch(url, { method: "POST", headers: { "Content-Type": type }, body, signal });
  } catch (error) {
    throw lost(error, signal);
  }
  if (response.ok) return response;
  const said = (await response.json().catch(() => null)) as { error?: unknown } | null;
  const detail = typeof said?.error === "string" ? said.error : `HTTP ${response.status}`;
  throw new CallError(response.status === 409 ? "no_engine" : "engine_broken", detail);
}

/** `POST /api/voice/transcribe?language=…`, the body being a WAV: `{"text": "…"}`. */
export async function transcribe(wav: ArrayBuffer, language: string, signal: AbortSignal): Promise<string> {
  const url = `/api/voice/transcribe?language=${encodeURIComponent(language)}`;
  const response = await post(url, "audio/wav", wav, signal);
  let answer: { text?: unknown };
  try {
    answer = await response.json();
  } catch (error) {
    throw lost(error, signal);
  }
  if (typeof answer.text !== "string") throw new CallError("engine_broken", "no text in the answer");
  return answer.text;
}

/** Whose voice: that of the bot of the call, or one to try. */
export interface Speaking {
  bot?: string;
  voice?: string;
}

/** `POST /api/voice/speak`, `{"text": "…"}`: PCM as it is made, its rate in `X-Sample-Rate`. */
export async function speak(text: string, signal: AbortSignal, who: Speaking = {}): Promise<Sound> {
  const body = JSON.stringify({ text, ...who });
  const response = await post("/api/voice/speak", "application/json", body, signal);
  const rate = Number(response.headers.get("X-Sample-Rate"));
  if (!response.body || !(rate > 0)) throw new CallError("engine_broken", "no sound in the answer");
  return { rate, stream: response.body };
}
