<script lang="ts">
  import type { Snippet } from "svelte";

  /**
   * A card that floats above the prompt, detached from its edges. It closes on
   * Escape or a tap outside, and gives the focus back to what opened it.
   */
  let {
    label,
    onclose,
    wide = false,
    children,
  }: { label: string; onclose: () => void; wide?: boolean; children: Snippet } = $props();

  const opener = document.activeElement as HTMLElement | null;

  const attach = (node: HTMLElement) => {
    // The keys that open a popup toggle it themselves.
    const outside = (e: Event) => {
      const target = e.target as Element;
      if (!node.contains(target) && !target.closest?.("[data-popup-key]")) onclose();
    };
    document.addEventListener("pointerdown", outside, true);
    return () => {
      document.removeEventListener("pointerdown", outside, true);
      const active = document.activeElement;
      if (opener?.isConnected && (active === document.body || node.contains(active))) {
        opener.focus({ preventScroll: true });
      }
    };
  };
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div
  class="popup"
  class:wide
  role="dialog"
  aria-label={label}
  tabindex="-1"
  {@attach attach}
  onkeydown={(e) => {
    if (e.key !== "Escape") return;
    e.preventDefault();
    e.stopPropagation();
    onclose();
  }}
>
  {@render children()}
</div>

<style>
  .popup {
    position: absolute;
    bottom: calc(100% + var(--bar-gap));
    left: 0;
    z-index: 3;
    display: flex;
    flex-direction: column;
    width: min(var(--popup-width), 100%);
    max-height: var(--popup-max-height);
    overflow: hidden;
    border: 1px solid var(--border);
    border-radius: var(--radius-float);
    background: var(--surface-2);
    box-shadow: var(--float-shadow);
  }
  .wide {
    width: 100%;
  }
  .popup:focus {
    outline: none;
  }
</style>
