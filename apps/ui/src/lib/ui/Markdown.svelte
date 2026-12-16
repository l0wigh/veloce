<script lang="ts">
  import { toFragment } from "./markdown";

  let { source }: { source: string } = $props();

  const render = (element: HTMLElement) => {
    const text = source;
    // At most once per frame while a reply streams in.
    const frame = requestAnimationFrame(() => element.replaceChildren(toFragment(text)));
    return () => cancelAnimationFrame(frame);
  };
</script>

<div class="markdown" {@attach render}></div>

<style>
  .markdown {
    overflow-wrap: anywhere;
  }
  .markdown :global(> * + *) {
    margin-top: var(--v-space-3);
  }
  .markdown :global(:is(h1, h2, h3, h4, h5, h6)) {
    font-size: var(--v-text-lg);
  }
  .markdown :global(:is(ul, ol)) {
    padding-left: var(--v-space-5);
  }
  .markdown :global(pre) {
    overflow-x: auto;
    padding: var(--v-space-3);
    border: 1px solid var(--v-border);
    border-radius: var(--v-radius-sm);
    background: var(--v-surface);
    overflow-wrap: normal;
  }
  .markdown :global(code) {
    font-family: var(--v-font-mono);
    font-size: 0.9em;
    color: var(--v-code-inline);
  }
  .markdown :global(pre code) {
    color: var(--v-ink);
  }
  .markdown :global(table) {
    display: block;
    overflow-x: auto;
    border-collapse: collapse;
  }
  .markdown :global(:is(th, td)) {
    padding: var(--v-space-1) var(--v-space-3);
    border: 1px solid var(--v-border-strong);
    /* Words stay whole in a narrow column: the table scrolls instead. */
    overflow-wrap: break-word;
  }
  .markdown :global(blockquote) {
    margin-inline: 0;
    padding-left: var(--v-space-3);
    border-left: 2px solid var(--v-border-strong);
    color: var(--v-muted);
  }
</style>
