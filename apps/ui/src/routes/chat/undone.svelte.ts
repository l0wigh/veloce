// Replies already undone: undoing again would reach an earlier one.
const KEY = "veloce.undone";

function read(): string[] {
  try {
    return JSON.parse(localStorage.getItem(KEY) ?? "[]");
  } catch {
    return [];
  }
}

class UndoneReplies {
  #keys = $state.raw<string[]>(read());

  has(conversation: number, callId: string): boolean {
    return this.#keys.includes(`${conversation}/${callId}`);
  }

  add(conversation: number, callId: string) {
    this.#keys = [...this.#keys, `${conversation}/${callId}`].slice(-100);
    try {
      localStorage.setItem(KEY, JSON.stringify(this.#keys));
    } catch {
      // Private browsing: remembered as long as the page.
    }
  }
}

export const undone = new UndoneReplies();
