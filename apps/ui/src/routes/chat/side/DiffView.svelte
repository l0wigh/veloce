<script lang="ts">
  import { Button, ScrollX } from "../../../lib/ui";
  import type { DiffLine } from "../../permissions/diff";
  import { visible } from "../../permissions/visible";
  import { t } from "./messages";

  /** `numbered`: the lines are those of the whole file; the place of an edit is not known. */
  let { lines, numbered = false }: { lines: DiffLine[]; numbered?: boolean } = $props();

  /** More are drawn when asked for. */
  const FIRST = 1500;
  let all = $state(false);
  const shown = $derived(all ? lines : lines.slice(0, FIRST));
</script>

{#if lines.length === 0}
  <p class="empty">{t("empty_file")}</p>
{:else}
  <ScrollX>
    <pre>{#each shown as line, i (i)}<span
          class="line"
          class:add={line.sign === "+"}
          class:del={line.sign === "-"}>{#if numbered}<span class="number" aria-hidden="true">{i + 1}</span>{/if}<span class="sign">{line.sign}</span>{visible(line.text) + "\n"}</span>{/each}</pre>
  </ScrollX>
  {#if shown.length < lines.length}
    <div><Button small onclick={() => (all = true)}>{t("more_lines", { n: lines.length - shown.length })}</Button></div>
  {/if}
{/if}

<style>
  pre {
    width: max-content;
    min-width: 100%;
    margin: 0;
    padding: var(--space-2) 0;
    background: var(--recessed);
    color: var(--text-1);
    font-family: var(--font-mono);
    font-size: var(--text-code);
    line-height: 1.5;
    tab-size: 4;
  }
  .line {
    display: block;
    padding-right: var(--space-3);
  }
  .add {
    background: var(--diff-add-bg);
    color: var(--diff-add-text);
  }
  .del {
    background: var(--diff-del-bg);
    color: var(--diff-del-text);
  }
  .sign {
    display: inline-block;
    width: 3ch;
    text-align: center;
  }
  .number {
    display: inline-block;
    min-width: 5ch;
    text-align: right;
    font-variant-numeric: tabular-nums;
    user-select: none;
  }
  .empty {
    color: var(--text-2);
    font-size: var(--text-sm);
  }
</style>
