<script lang="ts">
  import { mount, unmount } from "svelte";
  import CopyButton from "./CopyButton.svelte";
  import { toFragment } from "./markdown";

  /** `copy`: a compact "Copy" key on each block of code. */
  let { source, copy = false }: { source: string; copy?: boolean } = $props();

  const render = (element: HTMLElement) => {
    const text = source;
    const keys: Record<string, unknown>[] = [];
    // At most once per frame while a reply streams in.
    const frame = requestAnimationFrame(() => {
      element.replaceChildren(toFragment(text));
      if (!copy) return;
      for (const pre of element.querySelectorAll("pre")) {
        const box = document.createElement("div");
        box.className = "code";
        const key = document.createElement("div");
        key.className = "code-copy";
        pre.replaceWith(box);
        box.append(pre, key);
        keys.push(mount(CopyButton, { target: key, props: { text: pre.textContent ?? "" } }));
      }
    });
    return () => {
      cancelAnimationFrame(frame);
      keys.forEach((k) => unmount(k));
    };
  };
</script>

<div class="markdown" {@attach render}></div>

<style>
  .markdown {
    overflow-wrap: anywhere;
  }
  .markdown :global(> * + *) {
    margin-top: var(--space-3);
  }
  .markdown :global(:is(h1, h2, h3, h4, h5, h6)) {
    font-size: var(--text-lg);
  }
  .markdown :global(:is(ul, ol)) {
    padding-left: var(--space-5);
  }
  .markdown :global(pre) {
    overflow-x: auto;
    padding: var(--space-3);
    border: 1px solid var(--line);
    border-radius: var(--radius-sm);
    background: var(--recessed);
    overflow-wrap: normal;
  }
  /* The compact key floats on the top right corner of the block. */
  .markdown :global(.code) {
    position: relative;
  }
  .markdown :global(.code pre) {
    padding-right: 72px;
  }
  .markdown :global(.code-copy) {
    position: absolute;
    top: var(--space-1);
    right: var(--space-1);
  }
  .markdown :global(code) {
    font-family: var(--font-mono);
    font-size: 0.9em;
    color: var(--code-inline);
  }
  .markdown :global(pre code) {
    color: var(--text-1);
  }
  .markdown :global(table) {
    display: block;
    overflow-x: auto;
    border-collapse: collapse;
  }
  .markdown :global(:is(th, td)) {
    padding: var(--space-1) var(--space-3);
    border: 1px solid var(--border-strong);
    /* Words stay whole in a narrow column: the table scrolls instead. */
    overflow-wrap: break-word;
  }
  .markdown :global(blockquote) {
    margin-inline: 0;
    padding-left: var(--space-3);
    border-left: 2px solid var(--border-strong);
    color: var(--text-2);
  }
</style>
