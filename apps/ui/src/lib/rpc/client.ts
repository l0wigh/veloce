// JSON-RPC 2.0 over one WebSocket, reconnecting with backoff.
import type { ServerInfo } from "../proto/ServerInfo";
import type { MethodName, Methods, Notification } from "./methods";

export const DISCONNECTED = -1;
export const UNKNOWN_METHOD = -32601;
/** The same thing was changed elsewhere meanwhile. */
export const CONFLICT = -32001;

export class RpcError extends Error {
  constructor(
    readonly code: number,
    message: string,
    readonly data?: unknown,
  ) {
    super(message);
    this.name = "RpcError";
  }
}

/** The part of `WebSocket` the client uses. */
export interface SocketLike {
  send(data: string): void;
  close(): void;
  onopen: ((e: unknown) => void) | null;
  onclose: ((e: unknown) => void) | null;
  onerror: ((e: unknown) => void) | null;
  onmessage: ((e: { data: unknown }) => void) | null;
}

export type Status = "stopped" | "connecting" | "open" | "waiting";

export interface ClientOptions {
  url: () => string;
  socket?: (url: string) => SocketLike;
  /** First and longest delay between two attempts, in ms. */
  minDelay?: number;
  maxDelay?: number;
}

interface Call {
  method: string;
  params: unknown;
  resolve: (value: unknown) => void;
  reject: (error: RpcError) => void;
}

type Listeners<T> = Set<(value: T) => void>;

function listen<T>(set: Listeners<T>, fn: (value: T) => void): () => void {
  set.add(fn);
  return () => void set.delete(fn);
}

export class RpcClient {
  status: Status = "stopped";
  info: ServerInfo | null = null;

  private socket: SocketLike | null = null;
  private nextId = 1;
  private pending = new Map<number, Call>();
  /** Calls made while not connected, sent once the server has said hello. */
  private queue: Call[] = [];
  private attempts = 0;
  private timer: ReturnType<typeof setTimeout> | undefined;
  private helloTimer: ReturnType<typeof setTimeout> | undefined;
  private probeTimer: ReturnType<typeof setTimeout> | undefined;
  private connectingSince = 0;
  private notifications: Listeners<Notification> = new Set();
  private statuses: Listeners<Status> = new Set();
  private ready: Listeners<ServerInfo> = new Set();
  private drops: Listeners<boolean> = new Set();

  constructor(private readonly options: ClientOptions) {}

  onNotification(fn: (n: Notification) => void) {
    return listen(this.notifications, fn);
  }
  onStatus(fn: (s: Status) => void) {
    return listen(this.statuses, fn);
  }
  /** After each (re)connection: the moment to subscribe and reopen. */
  onReady(fn: (info: ServerInfo) => void) {
    return listen(this.ready, fn);
  }
  /** A connection was lost, or refused (`false`: it never opened). */
  onDrop(fn: (wasOpen: boolean) => void) {
    return listen(this.drops, fn);
  }

  /** Whether the server implements a method. */
  can(method: MethodName): boolean {
    return this.info?.capabilities.includes(method) ?? false;
  }

  start() {
    if (this.status === "stopped") this.connect();
  }

  stop() {
    clearTimeout(this.timer);
    clearTimeout(this.helloTimer);
    clearTimeout(this.probeTimer);
    this.helloTimer = undefined;
    this.probeTimer = undefined;
    const socket = this.socket;
    this.socket = null;
    socket?.close();
    this.fail([...this.pending.values(), ...this.queue]);
    this.pending.clear();
    this.queue = [];
    this.info = null;
    this.attempts = 0;
    this.setStatus("stopped");
  }

  /** The page is visible again or the network is back: do not wait. */
  wake() {
    if (this.status === "waiting") {
      clearTimeout(this.timer);
      this.connect();
    } else if (this.status === "open") {
      // A socket that slept may be dead without knowing it.
      if (this.probeTimer !== undefined) return;
      const socket = this.socket;
      this.probeTimer = setTimeout(() => {
        this.probeTimer = undefined;
        if (this.socket !== socket) return;
        // A dead open socket counts as a failed attempt: retry after the first delay.
        this.attempts = Math.max(1, this.attempts);
        this.lost(socket);
      }, 2000);
      const done = () => {
        clearTimeout(this.probeTimer);
        this.probeTimer = undefined;
      };
      this.call("server.hello").then(done, done);
    } else if (this.status === "connecting" && Date.now() - this.connectingSince > 2000) {
      // A connection started before sleep is hung: start over at once.
      const socket = this.socket;
      if (!socket) return;
      this.lost(socket);
      clearTimeout(this.timer);
      this.connect();
    }
  }

  call<K extends MethodName>(
    method: K,
    ...params: Record<string, never> extends Methods[K]["params"]
      ? [params?: Methods[K]["params"]]
      : [params: Methods[K]["params"]]
  ): Promise<Methods[K]["result"]> {
    return new Promise((resolve, reject) => {
      if (this.status === "stopped") {
        reject(new RpcError(DISCONNECTED, "disconnected"));
        return;
      }
      const call: Call = {
        method,
        params: params[0] ?? {},
        resolve: resolve as (v: unknown) => void,
        reject,
      };
      if (this.status === "open") this.send(call);
      else this.queue.push(call);
    });
  }

  private setStatus(status: Status) {
    if (this.status === status) return;
    this.status = status;
    this.statuses.forEach((fn) => fn(status));
  }

  private fail(calls: Call[]) {
    for (const call of calls) call.reject(new RpcError(DISCONNECTED, "disconnected"));
  }

  private send(call: Call) {
    const id = this.nextId++;
    this.pending.set(id, call);
    this.socket?.send(
      JSON.stringify({ jsonrpc: "2.0", id, method: call.method, params: call.params }),
    );
  }

  private connect() {
    this.setStatus("connecting");
    this.connectingSince = Date.now();
    const make = this.options.socket ?? ((url) => new WebSocket(url) as unknown as SocketLike);
    const socket = make(this.options.url());
    this.socket = socket;
    this.helloTimer = setTimeout(() => this.lost(socket), 10_000);
    socket.onopen = () => this.hello(socket);
    socket.onmessage = (e) => this.socket === socket && this.receive(String(e.data));
    socket.onclose = () => this.lost(socket);
    socket.onerror = () => {};
  }

  /** The connection only counts once the server has answered. */
  private hello(socket: SocketLike) {
    if (this.socket !== socket) return;
    this.send({
      method: "server.hello",
      params: {},
      resolve: (result) => {
        clearTimeout(this.helloTimer);
        this.helloTimer = undefined;
        this.info = result as ServerInfo;
        this.attempts = 0;
        this.setStatus("open");
        this.ready.forEach((fn) => fn(this.info!));
        this.queue.splice(0).forEach((call) => this.send(call));
      },
      reject: () => this.lost(socket),
    });
  }

  private lost(socket: SocketLike | null) {
    // Stopped, or already replaced.
    if (!socket || this.socket !== socket) return;
    clearTimeout(this.helloTimer);
    clearTimeout(this.probeTimer);
    this.helloTimer = undefined;
    this.probeTimer = undefined;
    const wasOpen = this.status === "open";
    this.socket = null;
    socket.close();
    const pending = [...this.pending.values()];
    this.pending.clear();
    this.fail(pending);
    const min = this.options.minDelay ?? 500;
    const max = this.options.maxDelay ?? 15000;
    const delay = Math.min(max, min * 2 ** this.attempts++);
    this.setStatus("waiting");
    this.timer = setTimeout(() => this.connect(), delay * (0.8 + Math.random() * 0.2));
    this.drops.forEach((fn) => fn(wasOpen));
  }

  private receive(data: string) {
    let message: {
      id?: unknown;
      method?: unknown;
      params?: unknown;
      result?: unknown;
      error?: { code: number; message: string; data?: unknown };
    };
    try {
      message = JSON.parse(data);
    } catch {
      return;
    }
    if (typeof message.method === "string") {
      this.notifications.forEach((fn) => fn(message as unknown as Notification));
      return;
    }
    const call = this.pending.get(message.id as number);
    if (!call) return;
    this.pending.delete(message.id as number);
    const { error } = message;
    if (error) call.reject(new RpcError(error.code, error.message, error.data));
    else call.resolve(message.result);
  }
}
