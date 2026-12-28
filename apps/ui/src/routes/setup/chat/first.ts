// The first conversation of the assistant: what is shown, and when. No DOM.
import type { Item, SentFile } from "../../../lib/stores/transcript";

/** What of a conversation these rules read. */
export interface Thread {
  items: Item[];
  running: boolean;
  /** Set once older messages were summarized. */
  summary?: string | null;
}

/** Nothing was said yet: the welcome stands for the empty state. */
export const untouched = (view: Thread) => view.items.length === 0 && !view.running && !view.summary;

/** Stops at the first reply: a long conversation is not walked. */
const answered = (view: Thread) =>
  !!view.summary ||
  view.items.some(
    (i) => i.kind === "turn" && i.status === "done" && i.blocks.some((b) => b.kind === "text" && b.text.trim() !== ""),
  );

export interface Failure {
  /** Changes with each new failure. */
  key: string;
  /** What to send again; `null` if it cannot be sent whole. */
  message: { text: string; attachments?: string[] } | null;
  /** Read back without its error, which is not stored: it has to be said. */
  silent: boolean;
}

/**
 * The first message got no reply: its turn failed, or, once read again, nothing
 * follows it. A turn the user stopped is not a failure.
 */
export function failure(view: Thread): Failure | null {
  if (view.running || answered(view)) return null;
  const last = view.items.findLast((i) => i.kind !== "warning");
  if (!last) return null;
  const silent = last.kind === "user" && !last.live;
  const failed = last.kind === "error" || (last.kind === "turn" && last.status === "error");
  if (!silent && !failed) return null;
  const sent = view.items.findLast((i) => i.kind === "user");
  return { key: last.key, message: sent ? resendable(sent.text, sent.files, !!sent.replied) : null, silent };
}

function resendable(text: string, files: SentFile[] = [], reply: boolean): Failure["message"] {
  if (reply || files.some((f) => !f.id || f.missing)) return null;
  return files.length ? { text, attachments: files.map((f) => f.id!) } : { text };
}

/** The first request of the first conversation comes with an explanation. */
export const explains = (
  saved: { conversation: number | null; permissionSeen: boolean },
  conversation: number,
) => !saved.permissionSeen && saved.conversation === conversation;

/**
 * Runs `send` once per `key`, however many clicks; after a failure it may run
 * again. `false`: nothing was done.
 */
export function once() {
  let taken: string | null = null;
  return async (key: string, send: () => Promise<unknown>): Promise<boolean> => {
    if (taken === key) return false;
    taken = key;
    try {
      await send();
      return true;
    } catch (e) {
      taken = null;
      throw e;
    }
  };
}
