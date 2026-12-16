// A server for the tests: a WebSocket that answers what the test says.
import { RpcClient, type SocketLike } from "../rpc/client";

export interface Request {
  id: number;
  method: string;
  params: Record<string, unknown>;
}

export class FakeSocket implements SocketLike {
  sent: Request[] = [];
  closed = false;
  onopen: SocketLike["onopen"] = null;
  onclose: SocketLike["onclose"] = null;
  onerror: SocketLike["onerror"] = null;
  onmessage: SocketLike["onmessage"] = null;

  send(data: string) {
    this.sent.push(JSON.parse(data));
  }
  close() {
    this.closed = true;
  }

  receive(message: unknown) {
    this.onmessage?.({ data: JSON.stringify(message) });
  }
  notify(method: string, params: unknown) {
    this.receive({ jsonrpc: "2.0", method, params });
  }
  /** Answers the oldest unanswered request of a method. */
  reply(method: string, result: unknown) {
    this.receive({ jsonrpc: "2.0", id: this.take(method).id, result });
  }
  fail(method: string, message: string, code = -32000) {
    this.receive({ jsonrpc: "2.0", id: this.take(method).id, error: { code, message } });
  }
  drop() {
    this.onclose?.({});
  }
  /** Opens the connection and answers `server.hello`. */
  accept(capabilities: string[] = []) {
    this.onopen?.({});
    this.reply("server.hello", { version: "0", protocol: 1, capabilities, default_folder: "/w" });
  }

  private answered = new Set<number>();
  private take(method: string): Request {
    const request = this.sent.find((r) => r.method === method && !this.answered.has(r.id));
    if (!request) throw new Error(`no pending ${method}`);
    this.answered.add(request.id);
    return request;
  }
}

export function fakeClient() {
  const sockets: FakeSocket[] = [];
  const client = new RpcClient({
    url: () => "ws://test/ws",
    socket: () => {
      const socket = new FakeSocket();
      sockets.push(socket);
      return socket;
    },
    minDelay: 100,
    maxDelay: 400,
  });
  return { client, sockets, socket: () => sockets[sockets.length - 1] };
}

/** Lets the promise continuations run. */
export const settle = async () => {
  for (let i = 0; i < 10; i++) await Promise.resolve();
};
