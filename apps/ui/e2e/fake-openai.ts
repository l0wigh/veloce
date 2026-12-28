// Stands for a model service: `/models` and a streamed `/chat/completions`.
// The first-run assistant does not offer the trial provider.
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";

/** `key` null: no key is asked, as Ollama. `silent.chat`: the chat fails. */
export async function fakeOpenAI(key: string | null, silent = { chat: false }) {
  const server = createServer((request, response) => {
    if (key !== null && request.headers.authorization !== `Bearer ${key}`) {
      response.writeHead(401).end('{"error":{"message":"wrong key"}}');
    } else if (request.url === "/v1/models") {
      response.writeHead(200, { "Content-Type": "application/json" });
      response.end(JSON.stringify({ data: [{ id: "tiny-model" }, { id: "big-model" }] }));
    } else if (request.url !== "/v1/chat/completions") {
      response.writeHead(404).end();
    } else if (silent.chat) {
      response.writeHead(400).end('{"error":{"message":"no credit left"}}');
    } else {
      response.writeHead(200, { "Content-Type": "text/event-stream" });
      for (const content of ["Hello ", "from the ", "fake model."]) {
        response.write(`data: ${JSON.stringify({ choices: [{ delta: { content } }] })}\n\n`);
      }
      const end = { choices: [{ delta: {}, finish_reason: "stop" }] };
      response.end(`data: ${JSON.stringify(end)}\n\ndata: [DONE]\n\n`);
    }
  });
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  return {
    url: `http://127.0.0.1:${(server.address() as AddressInfo).port}/v1`,
    close: () => server.close(),
  };
}
