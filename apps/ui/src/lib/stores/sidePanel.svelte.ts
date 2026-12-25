// The side view of a conversation: which tab is open, and on what. What it shows is
// derived from the transcript (routes/chat/side/derive.ts); nothing here is sent to the
// server nor kept after a reload.
export type SideTab = "code" | "artifact" | "plan" | "sources" | "calls";

interface View {
  open: boolean;
  tab: SideTab;
  /** What to show in the tab: a file path, or the id of a tool call. */
  target?: string;
}

class SidePanel {
  #views = $state<Record<string, View>>({});

  view(conversation: string): View {
    return this.#views[conversation] ?? { open: false, tab: "code" };
  }
  open(conversation: string, tab: SideTab, target?: string) {
    this.#views[conversation] = { open: true, tab, target };
  }
  close(conversation: string) {
    this.#views[conversation] = { ...this.view(conversation), open: false };
  }
  toggle(conversation: string) {
    const view = this.view(conversation);
    this.#views[conversation] = { ...view, open: !view.open };
  }
}

export const sidePanel = new SidePanel();
