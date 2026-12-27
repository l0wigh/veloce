// What a call sees of a conversation.
import { lastReply, pendingPermissions, type Transcript } from "../stores/transcript";
import { series } from "../../routes/chat/questions";
import type { Seen } from "./types";

export function seen(view: (Transcript & { loaded?: number }) | undefined, connected: boolean): Seen {
  const loaded = view?.loaded ?? 0;
  const reply = view && lastReply(view);
  if (!reply) return { connected, loaded, running: view?.running ?? false, turn: null, tool: false, waiting: null };
  const done = reply.status !== "running";
  const texts = reply.blocks.flatMap((b) => (b.kind === "text" ? [b.text] : []));
  // A block that something follows is whole, even without a final point.
  const over = reply.blocks.at(-1)?.kind !== "text";
  const permission = pendingPermissions(view)[0];
  const question = [...series(view).values()].find((s) => s.standing === "pending");
  return {
    connected,
    loaded,
    running: view.running,
    turn: { key: reply.key, text: texts.join("\n\n") + (over && texts.length ? "\n\n" : ""), done },
    tool: !done && reply.blocks.some((b) => b.kind === "tool" && !b.result),
    waiting: permission
      ? { id: permission.callId, kind: "permission" }
      : question
        ? { id: question.callId, kind: "question" }
        : null,
  };
}
