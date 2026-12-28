// Where the keyboard and the screen reader go when the screen changes.

/** `{@attach focused}` on a `tabindex="-1"` element: focused once it is there. */
export function focused(node: HTMLElement) {
  node.focus({ preventScroll: true });
}

/** `{@attach arrows}` on a `role="radiogroup"`: the arrows pick the next radio. */
export function arrows(group: HTMLElement) {
  const move = (event: KeyboardEvent) => {
    const forward = event.key === "ArrowDown" || event.key === "ArrowRight";
    if (!forward && event.key !== "ArrowUp" && event.key !== "ArrowLeft") return;
    const radios = [...group.querySelectorAll<HTMLElement>('[role="radio"]:not(:disabled)')];
    const at = radios.indexOf(document.activeElement as HTMLElement);
    if (at < 0) return;
    event.preventDefault();
    const next = radios[(at + (forward ? 1 : -1) + radios.length) % radios.length];
    next.focus();
    next.click();
  };
  group.addEventListener("keydown", move);
  return () => group.removeEventListener("keydown", move);
}
