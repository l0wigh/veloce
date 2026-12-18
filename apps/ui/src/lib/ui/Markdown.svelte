<script lang="ts">
  import { mount, unmount } from "svelte";
  import CodeBar from "./CodeBar.svelte";
  import { toFragment } from "./markdown";

  /** `copy`: a header on each block of code: language, fold, copy. */
  let {
    source,
    copy = false,
    mentions = false,
  }: { source: string; copy?: boolean; /** `@path`, `@bot`, `/skill` as chips. */ mentions?: boolean } =
    $props();

  /** Above this many lines a block is folded when it first appears. */
  const FOLD_FROM = 24;
  let counter = 0;
  /**
   * Whether each block is folded, by place in the text: a text that goes on
   * streaming is drawn again and again, and must not unfold what was folded
   * (nor fold what the reader was reading).
   */
  const folds = new WeakMap<HTMLElement, boolean[]>();

  const draw = (element: HTMLElement, text: string, keys: Record<string, unknown>[]) => {
    keys.splice(0).forEach((k) => unmount(k));
    element.replaceChildren(toFragment(text, { mentions }));
    if (!copy) return;
    const state = folds.get(element) ?? [];
    folds.set(element, state);
    element.querySelectorAll("pre").forEach((pre, n) => {
      const lines = pre.querySelectorAll(".l").length;
      const long = lines > FOLD_FROM;
      state[n] ??= long;
      const folded = long && state[n];
      const box = document.createElement("div");
      box.className = "code";
      box.classList.toggle("folded", folded);
      const head = document.createElement("div");
      head.className = "code-head";
      pre.id = `code-${++counter}`;
      pre.replaceWith(box);
      box.append(head, pre);
      const lang = /(?:^|\s)language-(\S+)/.exec(pre.querySelector("code")?.className ?? "")?.[1] ?? "";
      keys.push(
        mount(CodeBar, {
          target: head,
          props: {
            lang,
            text: pre.textContent ?? "",
            long,
            folded,
            controls: pre.id,
            onfold: (shut: boolean) => {
              state[n] = shut;
              box.classList.toggle("folded", shut);
            },
          },
        }),
      );
    });
  };

  const render = (element: HTMLElement) => {
    const text = source;
    const keys: Record<string, unknown>[] = [];
    let frame = 0;
    if (!element.firstChild) {
      // Nothing to flash: the first drawing is not waited for.
      draw(element, text, keys);
    } else {
      // At most once per frame while a reply streams in.
      frame = requestAnimationFrame(() => draw(element, text, keys));
    }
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
    min-width: 0;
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
  /* Code scrolls sideways inside its block, never past the bubble. */
  .markdown :global(pre) {
    overflow-x: auto;
    max-width: 100%;
    margin: 0;
    padding: var(--space-3);
    border: 1px solid var(--line);
    border-radius: var(--radius-sm);
    background: var(--recessed);
    overflow-wrap: normal;
    tab-size: 4;
  }
  .markdown :global(.code) {
    min-width: 0;
  }
  .markdown :global(.code-head) {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    padding: var(--space-1) var(--space-2);
    border: 1px solid var(--line);
    border-bottom: 0;
    border-radius: var(--radius-sm) var(--radius-sm) 0 0;
    background: var(--card);
  }
  .markdown :global(.code-head + pre) {
    border-top-left-radius: 0;
    border-top-right-radius: 0;
  }
  .markdown :global(.code.folded pre) {
    max-height: calc(12 * 1.5em + 2 * var(--space-3));
    overflow-y: hidden;
    -webkit-mask-image: linear-gradient(#000 70%, transparent);
    mask-image: linear-gradient(#000 70%, transparent);
  }
  /* A name in the human's text: mono, a little chip, nothing to click. */
  .markdown :global(.mention) {
    padding: 0 0.35em;
    border: 1px solid var(--line);
    border-radius: var(--radius-sm);
    background: var(--recessed);
    font-family: var(--font-mono);
    font-size: 0.9em;
    color: var(--code-inline);
    overflow-wrap: anywhere;
  }
  .markdown :global(code) {
    font-family: var(--font-mono);
    font-size: 0.9em;
    color: var(--code-inline);
  }
  .markdown :global(pre code) {
    display: block;
    width: max-content;
    min-width: 100%;
    line-height: 1.5;
    font-size: var(--text-code);
    color: var(--text-1);
    counter-reset: line;
  }
  /* The numbers are not text: copying a block gives the code alone. */
  .markdown :global(.l) {
    counter-increment: line;
  }
  .markdown :global(.l::before) {
    content: counter(line);
    display: inline-block;
    position: sticky;
    left: 0;
    box-sizing: content-box;
    width: 3ch;
    margin-right: var(--space-3);
    padding-right: var(--space-1);
    text-align: right;
    color: var(--text-3);
    background: var(--recessed);
    user-select: none;
  }
  .markdown :global(.l:only-child::before) {
    display: none;
  }
  .markdown :global(.tk-k) {
    color: var(--syn-keyword);
  }
  .markdown :global(.tk-s) {
    color: var(--syn-string);
  }
  .markdown :global(.tk-c) {
    color: var(--syn-comment);
    font-style: italic;
  }
  .markdown :global(.tk-n) {
    color: var(--syn-number);
  }
  .markdown :global(.tk-t) {
    color: var(--syn-type);
  }
  .markdown :global(.tk-p),
  .markdown :global(.tk-a) {
    color: var(--syn-key);
  }
  .markdown :global(.tk-v) {
    color: var(--syn-variable);
  }
  .markdown :global(.tk-add) {
    color: var(--diff-add-text);
    background: var(--diff-add-bg);
  }
  .markdown :global(.tk-del) {
    color: var(--diff-del-text);
    background: var(--diff-del-bg);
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
