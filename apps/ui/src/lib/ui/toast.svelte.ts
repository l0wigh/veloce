import { DISCONNECTED, RpcError, UNKNOWN_METHOD } from "../rpc/client";
import { t } from "./messages";

export interface Toast {
  id: number;
  message: string;
  tone: "info" | "ok" | "danger";
}

class Toasts {
  list = $state<Toast[]>([]);
  private next = 0;

  show(message: string, tone: Toast["tone"] = "info") {
    const id = this.next++;
    this.list.push({ id, message, tone });
    setTimeout(() => this.dismiss(id), tone === "danger" ? 8000 : 4000);
  }

  dismiss(id: number) {
    this.list = this.list.filter((toast) => toast.id !== id);
  }
}

export const toasts = new Toasts();

/** Plain words for a failed call; the server's messages are meant for people. */
export function errorText(error: unknown): string {
  if (error instanceof RpcError) {
    if (error.code === DISCONNECTED) return t("disconnected");
    if (error.code === UNKNOWN_METHOD) return t("unsupported");
  }
  return error instanceof Error ? error.message : String(error);
}

/** `action().catch(showError)` */
export function showError(error: unknown) {
  toasts.show(errorText(error), "danger");
}
