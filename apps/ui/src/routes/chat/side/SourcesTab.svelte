<script lang="ts">
  import type { SideTab } from "../../../lib/stores/sidePanel.svelte";
  import type { ToolBlock } from "../../../lib/stores/transcript";
  import { Icon } from "../../../lib/ui";
  import type { IconName } from "../../../lib/ui/Icon.svelte";
  import { visible } from "../../permissions/visible";
  import { count } from "../format";
  import { excerpt, linesOf, seen, webLink, type Seen, type Source } from "./derive";
  import { t } from "./messages";
  import { revealer, rowId } from "./reveal.svelte";

  let { sources, view }: { sources: Source[]; view: { tab: SideTab; target?: string } } = $props();

  const holds = (source: Source, callId?: string) => source.calls.find((c) => c.callId === callId);
  const lit = revealer(
    () => view.target && view,
    () => sources.find((s) => holds(s, view.target))?.key,
  );
  /** The passage asked for, else the last one read. */
  const passage = (source: Source) => holds(source, view.target) ?? source.calls[source.calls.length - 1];

  const ICONS: Record<Source["kind"], IconName> = {
    file: "file",
    doc: "tool-doc",
    page: "tool-web",
    search: "search",
    grep: "search",
  };
  let opened = $state<Record<string, boolean>>({});

  function place(source: Source, block: ToolBlock): string {
    if (source.kind !== "file" && source.kind !== "doc") return "";
    const lines = linesOf(block);
    if (!lines) return "";
    const { from, to } = lines;
    if (to === undefined) return t("source_from", { from });
    return to === from ? t("source_line", { from }) : t("source_lines", { from, to });
  }
  function missing({ gone, cut, part }: Seen): string {
    if (gone) return t("source_gone");
    if (cut) return t("source_cut", { n: count(cut) });
    return part ? t("source_part", { shown: count(part.shown), total: count(part.total) }) : "";
  }
</script>

<ol>
  {#each sources as source, i (source.key)}
    {@const block = passage(source)}
    {@const what = seen(block)}
    {@const link = source.kind === "page" ? webLink(source.target) : null}
    {@const lack = missing(what)}
    {@const about = [t(`source_${source.kind}`), place(source, block), source.calls.length > 1 ? t("source_times", { n: source.calls.length }) : ""]}
    <li id={rowId(source.key)} class:lit={lit.is(source.key)}>
      <div class="head">
        <span class="number">{i + 1}</span>
        <Icon name={ICONS[source.kind]} size={14} />
        <strong class:mono={source.kind === "file" || source.kind === "grep"}>
          {visible(what.title ?? source.target, !what.title)}
        </strong>
      </div>
      <p class="about">{about.filter(Boolean).join(" · ")}</p>
      {#if link}
        <a href={link} target="_blank" rel="noopener noreferrer">{visible(source.target, true)}</a>
      {/if}
      {#if lack}<p class="lack">{lack}</p>{/if}
      {#if what.text.trim()}
        {#if !opened[source.key]}<p class="excerpt">{visible(excerpt(what.text))}</p>{/if}
        <details bind:open={() => opened[source.key] ?? false, (open) => (opened[source.key] = open)}>
          <summary>{t("source_show")}</summary>
          <!-- Built only when opened: results can be large. -->
          {#if opened[source.key]}<pre>{visible(what.text)}</pre>{/if}
        </details>
      {:else if !what.gone}
        <p class="about">{t("source_empty")}</p>
      {/if}
    </li>
  {/each}
</ol>

<style>
  ol {
    display: flex;
    flex-direction: column;
    gap: 10px;
    margin: 0;
    padding: 14px;
    list-style: none;
  }
  li {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    min-width: 0;
    padding: var(--space-3);
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
    background: var(--surface);
    transition: background-color var(--dur-panel) ease;
  }
  li.lit {
    border-color: var(--accent-border);
    background: var(--accent-soft);
  }
  .head {
    display: flex;
    align-items: baseline;
    gap: var(--space-2);
  }
  .head :global(svg) {
    flex-shrink: 0;
    align-self: center;
    color: var(--text-2);
  }
  .number {
    flex-shrink: 0;
    color: var(--text-2);
    font-size: var(--text-xs);
    font-variant-numeric: tabular-nums;
  }
  strong {
    min-width: 0;
    font-size: var(--text-xs);
    font-weight: 600;
    overflow-wrap: anywhere;
  }
  p {
    margin: 0;
    font-size: var(--text-xs);
    overflow-wrap: anywhere;
  }
  .about,
  .excerpt {
    color: var(--text-2);
  }
  .excerpt {
    display: -webkit-box;
    overflow: hidden;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 4;
    line-clamp: 4;
    white-space: pre-line;
  }
  .lack {
    font-weight: 500;
  }
  a {
    color: var(--accent-text);
    font-size: var(--text-xs);
    overflow-wrap: anywhere;
  }
  summary {
    width: fit-content;
    padding: var(--space-1) 0;
    color: var(--text-2);
    font-size: var(--text-xs);
    cursor: pointer;
  }
  @media (max-width: 799px) {
    summary {
      padding: 11px 0;
    }
  }
  pre {
    max-height: 420px;
    margin: 0;
    padding: var(--space-2) var(--space-3);
    overflow: auto;
    overscroll-behavior: contain;
    border-radius: var(--radius-sm);
    background: var(--recessed);
    font-family: var(--font-mono);
    font-size: var(--text-code);
    line-height: 1.5;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
</style>
