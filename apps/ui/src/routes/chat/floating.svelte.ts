// Which floating card is open: the calls card, a card of the prompt, or the
// conversation's info card under the top bar. Only one at a time, as in the mock-up.
export const floating = $state<{ open: "calls" | "goal" | "prompt" | "info" | null }>({ open: null });
