<script lang="ts">
  import type { Snippet } from "svelte";
  import type { HTMLAttributes } from "svelte/elements";

  /**
   * A part of the strip above the prompt (goal, calls): its line, and the panel
   * that unfolds above. `panel` is drawn (hidden when folded) only if given.
   */
  let {
    open = false,
    panel,
    children,
    ...rest
  }: { open?: boolean; panel?: Snippet; children: Snippet } & HTMLAttributes<HTMLDivElement> = $props();
</script>

<div {...rest} class="frame" class:open>
  {#if panel}
    <div class="panel" hidden={!open}>
      <div class="inner">{@render panel()}</div>
    </div>
  {/if}
  {@render children()}
</div>

<style>
  /* A part of the single status strip: its line in the strip, its panel above the whole strip. */
  .frame {
    display: flex;
    flex: 1 1 0;
    min-width: 0;
    font-size: var(--text-xs);
  }
  .frame + :global(.frame) {
    border-left: 1px solid var(--border);
  }
  .panel {
    position: absolute;
    right: 0;
    bottom: calc(100% + var(--space-1));
    left: 0;
    z-index: 3;
    overflow: hidden;
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-md);
    background: var(--canvas);
    box-shadow: var(--float-shadow);
  }
  .panel[hidden] {
    display: none;
  }
  .inner {
    container: bar / inline-size;
  }
  .frame :global(.line) {
    display: flex;
    flex: 1;
    flex-direction: row;
    flex-wrap: nowrap;
    align-items: center;
    gap: var(--space-2);
    min-width: 0;
    height: var(--bar-line);
    padding: 0 10px;
    color: var(--text-2);
    transition: background-color var(--dur-fast) ease;
  }
  @media (hover: hover) and (pointer: fine) {
    .frame :global(.line:hover) {
      background: var(--surface);
    }
  }
</style>
