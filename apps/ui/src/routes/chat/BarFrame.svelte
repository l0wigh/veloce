<script lang="ts">
  import type { Snippet } from "svelte";
  import type { HTMLAttributes } from "svelte/elements";

  /**
   * The frame of the bars above the prompt (goal, calls): one border, one
   * radius; the panel that unfolds sits above the line, in the same frame,
   * a filet between them. `panel` is drawn (hidden when folded) only if given.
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
  .frame {
    container: bar / inline-size;
    position: relative;
    overflow: hidden;
    border: 1px solid var(--line-strong);
    border-radius: var(--radius-bar);
    background: var(--card);
    box-shadow: var(--float-shadow);
    font-size: var(--text-xs);
  }
  .panel[hidden] {
    display: none;
  }
  .inner {
    border-bottom: 1px solid var(--line);
  }
  /* The folded line: the height of a cartouche's row (42px with the frame). */
  .frame :global(.line) {
    display: flex;
    flex-direction: row;
    flex-wrap: nowrap;
    align-items: center;
    gap: var(--space-2);
    width: 100%;
    height: var(--bar-line);
    padding: 0 10px;
    color: var(--text-2);
    transition: background-color var(--dur-fast) ease;
  }
  @media (hover: hover) and (pointer: fine) {
    .frame :global(.line:hover) {
      background: var(--card-hover);
    }
  }
</style>
