// Which floating card is open above the prompt: the calls card or a card of the
// prompt. Only one at a time, as in the mock-up.
export const floating = $state<{ open: "calls" | "prompt" | null }>({ open: null });
