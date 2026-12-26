// Stands for the speech engines: another server that listens and speaks as
// OpenAI does, and what the microphone of the browser hears.
import { writeFileSync } from "node:fs";
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";

/** A WAV, 16 bits, mono; `loud` says how loud it is at a time, in seconds. */
function wav(rate: number, seconds: number, loud: (at: number) => number): Buffer {
  const count = Math.round(rate * seconds);
  const out = Buffer.alloc(44 + count * 2);
  out.write("RIFF", 0);
  out.writeUInt32LE(36 + count * 2, 4);
  out.write("WAVEfmt ", 8);
  out.writeUInt32LE(16, 16);
  out.writeUInt16LE(1, 20);
  out.writeUInt16LE(1, 22);
  out.writeUInt32LE(rate, 24);
  out.writeUInt32LE(rate * 2, 28);
  out.writeUInt16LE(2, 32);
  out.writeUInt16LE(16, 34);
  out.write("data", 36);
  out.writeUInt32LE(count * 2, 40);
  for (let i = 0; i < count; i++) {
    const at = i / rate;
    const wave = Math.sin(2 * Math.PI * 180 * at) + 0.5 * Math.sin(2 * Math.PI * 720 * at);
    out.writeInt16LE(Math.round(wave * loud(at) * 20_000), 44 + i * 2);
  }
  return out;
}

/** Someone who says a sentence of a second, then is silent for five, again and again. */
export function writeMicrophone(path: string) {
  writeFileSync(path, wav(48_000, 7, (at) => (at > 1 && at < 2.2 ? 0.8 : 0)));
}

export async function fakeVoice() {
  /** What the next sounds say, in order; nothing once it is empty. */
  const heard: string[] = [];
  const spoken: string[] = [];
  const sounds: Buffer[] = [];
  let status = 200;
  const server = createServer((request, response) => {
    const chunks: Buffer[] = [];
    request.on("data", (c: Buffer) => chunks.push(c));
    request.on("end", () => {
      const body = Buffer.concat(chunks);
      if (status !== 200) {
        response.writeHead(status, { "Content-Type": "application/json" });
        response.end('{"error":{"message":"out of memory"}}');
      } else if (request.url === "/v1/audio/transcriptions") {
        sounds.push(body);
        response.writeHead(200, { "Content-Type": "application/json" });
        response.end(JSON.stringify({ text: heard.shift() ?? "" }));
      } else {
        spoken.push(String(JSON.parse(body.toString()).input));
        response.writeHead(200, { "Content-Type": "audio/wav" });
        response.end(wav(24_000, 1.2, () => 0.3));
      }
    });
  });
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  const url = `http://127.0.0.1:${(server.address() as AddressInfo).port}/v1`;
  const side = (name: string) => `[voice.${name}]\nengine = "openai"\nurl = "${url}"\nmodel = "fake"\n`;
  return {
    heard,
    spoken,
    sounds,
    /** For `config.toml`. */
    config: `\n${side("input")}\n${side("output")}`,
    fail: (code: number) => void (status = code),
    close: () => server.close(),
  };
}
