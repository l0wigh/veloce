// Whether this browser is paired, and the state of the connection.
import type { Device } from "../proto/Device";
import type { ServerInfo } from "../proto/ServerInfo";
import type { RpcClient, Status } from "../rpc/client";
import * as http from "../rpc/http";
import type { MethodName } from "../rpc/methods";

export type Auth = "loading" | "anonymous" | "paired" | "unreachable";

export class SessionStore {
  auth = $state<Auth>("loading");
  device = $state<Device | null>(null);
  status = $state<Status>("stopped");
  info = $state.raw<ServerInfo | null>(null);
  private retry: ReturnType<typeof setTimeout> | undefined;

  constructor(
    private readonly client: RpcClient,
    private readonly api: Pick<typeof http, "getSession" | "pair"> = http,
    private readonly onSignOut: () => void = () => {},
  ) {
    client.onStatus((s) => (this.status = s));
    client.onReady((info) => (this.info = info));
    // A refused connection may mean that this device has been revoked.
    client.onDrop(() => void this.verify());
  }

  /** Whether the server implements a method: hide what it cannot do. */
  can(method: MethodName): boolean {
    return this.info?.capabilities.includes(method) ?? false;
  }

  async start() {
    clearTimeout(this.retry);
    try {
      this.device = await this.api.getSession();
    } catch {
      this.auth = "unreachable";
      this.retry = setTimeout(() => void this.start(), 3000);
      return;
    }
    if (this.device) this.connected();
    else this.signedOut();
  }

  /** "Try again" of the offline mark: reconnect now instead of waiting for the next try. */
  reconnect() {
    if (this.auth === "unreachable") void this.start();
    else this.client.wake();
  }

  /** Throws `HttpError` (403 or 429). */
  async pair(secret: string, name?: string) {
    this.device = await this.api.pair(secret, name);
    this.connected();
  }

  private connected() {
    this.auth = "paired";
    this.client.start();
  }

  private signedOut() {
    this.auth = "anonymous";
    this.device = null;
    this.info = null;
    this.client.stop();
    this.onSignOut();
  }

  private async verify() {
    try {
      if (!(await this.api.getSession())) this.signedOut();
    } catch {
      // Server down: the client keeps trying.
    }
  }
}
