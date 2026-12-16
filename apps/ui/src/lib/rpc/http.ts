// The HTTP routes of docs/PROTOCOL.md. The device cookie travels by itself.
import type { Device } from "../proto/Device";

export class HttpError extends Error {
  constructor(readonly status: number) {
    super(`HTTP ${status}`);
    this.name = "HttpError";
  }
}

/** `null` when this browser is not paired. */
export async function getSession(): Promise<Device | null> {
  const response = await fetch("/api/session", { cache: "no-store" });
  if (response.status === 401) return null;
  if (!response.ok) throw new HttpError(response.status);
  return ((await response.json()) as { device: Device }).device;
}

/** `secret` is the one of a pairing link, or a typed code. 403: invalid, used or expired; 429: too many attempts. */
export async function pair(secret: string, name?: string): Promise<Device> {
  const response = await fetch("/api/pair", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ secret, name }),
  });
  if (!response.ok) throw new HttpError(response.status);
  return ((await response.json()) as { device: Device }).device;
}
