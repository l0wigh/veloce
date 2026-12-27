<script module lang="ts">
  import { bots } from "../../lib/stores";
  import {
    Loading, showError,
  } from "../../lib/ui";
  import { Rights } from "./rights.svelte";

  // Kept across screens: a change still being saved stays in line, and its
  // failure is still here on the way back.
  const rights = new Rights(
    { get: (bot) => bots.get(bot), update: (spec, base) => bots.update(spec, undefined, base) },
    ({ error }) => showError(error),
  );
</script>

<script lang="ts">
  import { untrack } from "svelte";
  import { router } from "../../lib/router/router.svelte";
  import { session } from "../../lib/stores";
  import {
    Avatar, BotFrame, Button, Chip, confirm, EmptyState, errorText, Notice, Page, ScrollX, } from "../../lib/ui";
  import { TOOLS } from "../bots/form";
  import { t as botText } from "../bots/messages";
  import { t } from "./messages";
  import type { Failure, Right } from "./rights.svelte";

  const allowed = $derived(session.can("bot.get") && session.can("bot.update"));
  const sorted = $derived([...bots.names].sort((a, b) => a.localeCompare(b)));

  // The command line may have changed the bots.
  $effect(() => {
    if (session.info) void bots.refresh().catch(showError);
  });

  $effect(() => {
    const names = bots.names;
    if (allowed) untrack(() => void rights.load(names));
  });

  const label = (right: Right) =>
    right === "create_bots" ? botText("can_create_bots") : botText(`tool_${right}`);

  const failureText = ({ bot, right, error }: Failure) =>
    right
      ? t("not_saved", { bot, tool: label(right), error: errorText(error) })
      : t("not_read", { bot, error: errorText(error) });

  async function everywhere(right: Right) {
    const on = rights.all(sorted, right) !== "on";
    const tool = label(right);
    const ok = await confirm({
      title: t(on ? "allow_title" : "cut_title", { tool }),
      message: t("all_warning"),
      confirmLabel: t(on ? "allow" : "cut"),
      danger: true,
    });
    if (ok) await rights.setAll(sorted, right, on);
  }

  /** The box shows what is saved, not what the browser ticks by itself. */
  function clickAll(event: MouseEvent, right: Right) {
    event.preventDefault();
    // After the browser has put the box back, or it would undo what we show.
    setTimeout(() => void everywhere(right));
  }
</script>

{#snippet boxes(right: Right)}
  {#each sorted as bot (bot)}
    <td>
      {#if rights.details[bot]}
        <label title={right === "create_bots" && rights.details[bot]?.spec.parent ? t("child") : undefined}>
          <input
            type="checkbox"
            aria-label="{label(right)}, {bot}"
            checked={rights.allows(bot, right)}
            disabled={!rights.canSet(bot, right)}
            onchange={(e) => rights.set(bot, right, e.currentTarget.checked)}
          />
        </label>
      {:else}
        <span class="muted">—</span>
      {/if}
    </td>
  {/each}
{/snippet}

<Page title={t("title")} back="/bots" backOnDesktop>
  {#if session.info && !allowed}
    <EmptyState title={t("unsupported")} />
  {:else if !bots.loaded || !session.info}
    <Loading />
  {:else if sorted.length === 0}
    <EmptyState title={t("none")} />
  {:else}
    {#each rights.failures.filter((f) => sorted.includes(f.bot)) as failure (`${failure.bot} ${failure.right}`)}
      <Notice tone="danger" role="alert">
        {failureText(failure)}
        {#snippet action()}
          <Button small onclick={() => rights.dismiss(failure)}>{t("hide")}</Button>
        {/snippet}
      </Notice>
    {/each}

    <div class="matrix"><ScrollX>
      <table aria-label={t("title")}>
        <thead>
          <tr>
            <th scope="col">{t("tool")}</th>
            <th scope="col" class="all">{t("all")}</th>
            {#each sorted as bot (bot)}
              {@const details = rights.details[bot]}
              <th scope="col">
                <a href="/bots/{bot}" onclick={router.follow}>
                  <BotFrame size="md" {bot}><Avatar {bot} size={24} /></BotFrame>
                  <span>{bot}</span>
                </a>
                {#if details}
                  <small class:risky={details.spec.policy === "yolo"} title={botText(`policy_${details.spec.policy}`)}>
                    {t(`profile_${details.spec.policy}`)}
                  </small>
                  {#if details.project}<Chip tone="info">{botText("project")}</Chip>{/if}
                {:else if details === null}
                  <Chip tone="info">{t("unreadable")}</Chip>
                {/if}
              </th>
            {/each}
          </tr>
        </thead>
        <tbody>
          {#each TOOLS as tool (tool)}
            {@const state = rights.all(sorted, tool)}
            <tr>
              <th scope="row">{label(tool)}</th>
              <td class="all">
                <label>
                  <input
                    type="checkbox"
                    aria-label="{label(tool)}, {t('all')}"
                    checked={state === "on"}
                    indeterminate={state === "mixed"}
                    disabled={state === null}
                    onclick={(e) => clickAll(e, tool)}
                  />
                </label>
              </td>
              {@render boxes(tool)}
            </tr>
          {/each}
        </tbody>
        <tbody class="apart">
          <tr>
            <th scope="row">{label("create_bots")}</th>
            <td class="all"></td>
            {@render boxes("create_bots")}
          </tr>
        </tbody>
      </table>
    </ScrollX></div>

    <p class="note">{t("note_new")}</p>
    <p class="note">{t("note_call")}</p>
  {/if}
</Page>

<style>
  .matrix {
    flex-shrink: 0;
    min-width: 0;
    overflow: hidden;
    border: var(--hairline) solid var(--border);
    border-radius: var(--radius-md);
  }
  table {
    width: 100%;
    border-collapse: separate;
    border-spacing: 0;
    font-size: var(--text-sm);
  }
  th,
  td {
    min-width: var(--touch);
    padding: var(--space-1) var(--space-2);
    border-bottom: var(--hairline) solid var(--border);
    text-align: center;
  }
  tr > th:first-child {
    position: sticky;
    left: 0;
    z-index: 1;
    width: var(--table-label-width);
    min-width: var(--table-label-width);
    max-width: var(--table-label-width);
    border-right: var(--hairline) solid var(--border);
    background: var(--canvas);
    text-align: left;
    font-weight: 500;
    line-height: 1.3;
  }
  @media (min-width: 800px) {
    tr > th:first-child {
      width: var(--tile-md);
      min-width: var(--tile-md);
      max-width: var(--tile-md);
      padding-left: var(--space-3);
    }
  }
  thead th,
  thead tr > th:first-child {
    padding-block: var(--space-2);
    background: var(--surface);
    color: var(--text-2);
    font-size: var(--text-xs);
    font-weight: 600;
    vertical-align: bottom;
  }
  /* Acts on every bot: set apart from the bots' own columns. */
  tbody .all {
    background: var(--surface);
  }
  .all {
    border-right: var(--hairline) solid var(--border);
  }
  tbody:not(.apart) tr:last-child > * {
    border-bottom: 0;
  }
  @media (hover: hover) and (pointer: fine) {
    tbody tr:hover > * {
      background: var(--surface-hover);
    }
  }
  .apart th,
  .apart td {
    border-top: var(--hairline) solid var(--border-strong);
    border-bottom: 0;
  }
  a {
    display: flex;
    flex-direction: column;
    align-items: center;
    min-width: var(--table-column-min);
    max-width: var(--table-column-max);
    min-height: var(--touch);
    margin: 0 auto;
    gap: var(--space-1);
    color: var(--text-1);
    overflow-wrap: anywhere;
    text-decoration: none;
  }
  small {
    display: block;
    color: var(--text-2);
    font-weight: 400;
  }
  .risky {
    color: var(--danger-text);
  }
  .note {
    color: var(--text-2);
    font-size: var(--text-xs);
  }
  label {
    display: grid;
    place-items: center;
    min-width: var(--touch);
    min-height: var(--touch);
    cursor: pointer;
  }
  label:has(input:disabled) {
    cursor: not-allowed;
  }
  input {
    width: var(--check-size);
    height: var(--check-size);
    margin: 0;
    /* Reached with the keyboard, a box is not left under the fixed column. */
    scroll-margin-left: calc(var(--tile-md) + var(--space-3));
    accent-color: var(--accent);
  }
</style>
