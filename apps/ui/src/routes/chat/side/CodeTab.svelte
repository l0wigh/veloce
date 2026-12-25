<script lang="ts">
  import { untrack } from "svelte";
  import { Button, CopyButton } from "../../../lib/ui";
  import { visible } from "../../permissions/visible";
  import { botLabel, describe, title } from "../tools";
  import {
    contentOf,
    diffOf,
    fileState,
    hunksOf,
    samePath,
    totals,
    type Change,
    type ChangedFile,
  } from "./derive";
  import DiffView from "./DiffView.svelte";
  import FileText from "./FileText.svelte";
  import { t } from "./messages";

  let {
    files,
    more = 0,
    target,
    onpick,
  }: { files: ChangedFile[]; more?: number; target?: string; onpick: (path: string) => void } = $props();

  // The last one changed when the tab opens: it does not move under the reader afterwards.
  const first = untrack(() => files.at(-1)?.path);
  const file = $derived(
    (target !== undefined && files.find((f) => f.path === samePath(target))) ||
      files.find((f) => f.path === first) ||
      files[0],
  );
  let diff = $state(true);
  // Of the file on screen only.
  const content = $derived(contentOf(file));
  const copied = $derived(content.whole ? content.text : content.pieces.join("\n"));

  /** The tool and what it worked on: the command of a shell. */
  function source(change: Change & { kind: "server" }) {
    const d = describe(change.tool, change.args);
    return d.target && d.tool !== "write" && d.tool !== "edit" ? `${title(d)} · ${d.target}` : title(d);
  }

  const name = (path: string) => path.split("/").pop() || path;
  const folder = (path: string) => path.slice(0, path.length - name(path).length);
</script>

{#snippet counts(file: ChangedFile)}
  {@const { added, removed } = totals(file)}
  {@const state = fileState(file)}
  <span class="counts">
    {#if state}<span class="state">{t(`state_${state}`)}</span>{/if}
    <span class="sr">{t("lines", { added, removed })}</span>
    <span class="added" aria-hidden="true">+{added}</span>
    <span class="removed" aria-hidden="true">−{removed}</span>
  </span>
{/snippet}

{#if files.length > 1}
  <ul aria-label={t("files")}>
    {#each files as f (f.path)}
      <li>
        <button type="button" aria-current={f === file} title={visible(f.path, true)} onclick={() => onpick(f.path)}>
          <span class="path"><span class="name">{visible(name(f.path), true)}</span> <span class="folder">{visible(folder(f.path), true)}</span></span>
          {@render counts(f)}
        </button>
      </li>
    {/each}
  </ul>
{/if}
{#if more}<p class="note more">{t(more === 1 ? "unlisted_one" : "unlisted_other", { n: more })}</p>{/if}

<div class="bar">
  <span class="current" title={visible(file.path, true)}>{visible(files.length > 1 ? name(file.path) : file.path, true)}</span>
  {#if files.length === 1}{@render counts(file)}{/if}
  <span class="keys">
    <Button small onclick={() => (diff = !diff)}>{diff ? t("diff_hide") : t("diff_show")}</Button>
    {#if copied}<CopyButton text={copied} />{/if}
  </span>
</div>

<div class="body">
  {#if diff}
    {#each file.changes as change, i (change.key)}
      <section>
        {#if change.kind === "server"}
          {@const { file: seen } = change}
          <h3>{t(`${seen.kind}_${change.shared ? "during" : "by"}`, { bot: visible(botLabel(change.bot)) })}</h3>
          <p class="note source">{visible(source(change), true)}</p>
          {#if seen.why_no_diff}
            <p class="note">{t(seen.why_no_diff === "large" && seen.diff ? "why_cut" : `why_${seen.why_no_diff}`)}</p>
          {:else if !seen.diff}
            <p class="note">{t("no_lines")}</p>
          {/if}
          {#each hunksOf(seen) as hunk, j (j)}
            <p class="note hunk">{hunk.header}</p>
            <DiffView lines={hunk.lines} />
          {/each}
        {:else}
          <h3>{t(`change_${change.kind}`, { bot: visible(botLabel(change.bot)) })}</h3>
          {#if change.kind === "write" && i === 0}<p class="note">{t("before_unknown")}</p>{/if}
          <DiffView lines={diffOf(change).lines} numbered={change.kind === "write"} />
        {/if}
      </section>
    {/each}
  {:else if content.whole}
    <p class="note">{t("content_whole")}</p>
    <FileText text={content.text} path={file.path} />
  {:else}
    <p class="note">{t("content_pieces")}</p>
    {#each content.pieces as piece, i (i)}
      <FileText text={piece} path={file.path} />
    {/each}
  {/if}
</div>

<style>
  ul {
    max-height: 168px;
    margin: 0;
    padding: var(--space-1);
    overflow-y: auto;
    overscroll-behavior: contain;
    border-bottom: 1px solid var(--border);
    list-style: none;
  }
  button {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-2);
    width: 100%;
    min-height: 32px;
    padding: 0 var(--space-2);
    border: 0;
    border-radius: var(--radius-sm);
    background: none;
    color: var(--text-1);
    font-size: var(--text-xs);
    text-align: left;
    cursor: pointer;
  }
  button:focus-visible {
    outline-offset: -2px;
  }
  button[aria-current="true"] {
    background: var(--accent-soft);
  }
  @media (hover: hover) and (pointer: fine) {
    button:hover:not([aria-current="true"]) {
      background: var(--surface-hover);
    }
  }
  @media (max-width: 799px) {
    button {
      min-height: var(--touch);
    }
  }
  .path {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .name,
  .current {
    font-family: var(--font-mono);
    font-weight: 500;
  }
  .folder {
    color: var(--text-2);
  }
  .counts {
    position: relative;
    display: inline-flex;
    flex-shrink: 0;
    gap: var(--space-1);
    font-size: var(--text-xs);
    font-variant-numeric: tabular-nums;
  }
  .added {
    color: var(--success-text);
  }
  .removed {
    color: var(--danger-text);
  }
  .sr {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }
  .bar {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: var(--space-2);
    padding: var(--space-2) var(--space-3);
    border-bottom: 1px solid var(--border);
    background: var(--surface);
  }
  .current {
    min-width: 0;
    font-size: var(--text-xs);
    overflow-wrap: anywhere;
  }
  .keys {
    display: flex;
    gap: 6px;
    margin-left: auto;
  }
  .body,
  section {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    min-width: 0;
  }
  .body {
    gap: var(--space-4);
    padding: var(--space-3);
  }
  h3,
  .note {
    margin: 0;
    color: var(--text-2);
    font-size: var(--text-xs);
    font-weight: 500;
    overflow-wrap: anywhere;
  }
  .note {
    font-weight: 400;
  }
  .source,
  .hunk {
    font-family: var(--font-mono);
  }
  .source {
    display: -webkit-box;
    overflow: hidden;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 3;
    line-clamp: 3;
  }
  .more {
    padding: var(--space-2) var(--space-3);
    border-bottom: 1px solid var(--border);
  }
  .state {
    color: var(--text-2);
  }
</style>
