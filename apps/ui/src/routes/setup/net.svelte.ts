// What the assistant says of the connection to the server.
import { session } from "../../lib/stores";

class Net {
  #online = $state(typeof navigator === "undefined" || navigator.onLine);

  constructor() {
    if (typeof window === "undefined") return;
    window.addEventListener("online", () => (this.#online = true));
    window.addEventListener("offline", () => (this.#online = false));
  }

  /** The browser may be offline and still reach a Veloce on the same computer. */
  get state(): "open" | "offline" | "reconnecting" {
    if (session.status === "open" || !session.info) return "open";
    return this.#online ? "reconnecting" : "offline";
  }

  get ok(): boolean {
    return session.status === "open";
  }
}

export const net = new Net();
