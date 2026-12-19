<script lang="ts">
  import type { Snippet } from "svelte";
  import { Button, PixelIcon } from "../../lib/ui";
  import { t as words } from "../../lib/ui/messages";

  /**
   * A card that floats above the prompt, detached from its edges. It closes on
   * Escape or a tap outside, and gives the focus back to what opened it.
   */
  let {
    label,
    onclose,
    wide = false,
    head,
    children,
  }: {
    label: string;
    onclose: () => void;
    wide?: boolean;
    /** A title line with a "Close" key. The wide card brings its own. */
    head?: boolean;
    children: Snippet;
  } = $props();

  const opener = document.activeElement as HTMLElement | null;

  const attach = (node: HTMLElement) => {
    // The keys that open a popup toggle it themselves.
    const outside = (e: Event) => {
      const target = e.target as Element;
      if (!node.contains(target) && !target.closest?.("[data-popup-key]")) onclose();
    };
    // The focus may be nowhere (the key that held it was replaced by another view) or
    // still on the key that opened the card: Escape closes it all the same.
    const escape = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || e.defaultPrevented) return;
      const active = document.activeElement;
      if (active !== document.body && !active?.closest("[data-popup-key]")) return;
      onclose();
    };
    document.addEventListener("pointerdown", outside, true);
    document.addEventListener("keydown", escape);
    return () => {
      document.removeEventListener("pointerdown", outside, true);
      document.removeEventListener("keydown", escape);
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
  {#if head ?? !wide}
    <div class="head">
      <span>{label}</span>
      <Button icon aria-label={words("close")} title={words("close")} onclick={onclose}>
        <PixelIcon name="close" />
      </Button>
    </div>
  {/if}
  {@render children()}
</div>

<style>
  /* The mock-up's floating card: 14px radius, a strong filet, the floating shadow. */
  .popup {
    position: absolute;
    bottom: calc(100% + var(--bar-gap));
    left: 0;
    z-index: 3;
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    width: min(var(--popup-width), 100%);
    max-height: var(--popup-max-height);
    padding: var(--space-2);
    overflow: hidden;
    border: 1px solid var(--line-strong);
    border-radius: var(--radius-float);
    background: var(--card);
    box-shadow: var(--float-shadow);
  }
  .wide {
    width: 100%;
    gap: 0;
    padding: 0;
  }
  .head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 2px var(--space-2) var(--space-1);
    color: var(--text-2);
    font-size: var(--text-xs);
    font-weight: 600;
  }
  .popup:focus {
    outline: none;
  }
</style>
