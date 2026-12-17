<script module lang="ts">
  import { bots } from "../../lib/stores";
  import { showError } from "../../lib/ui";
  import { Rights } from "./rights.svelte";

  // Kept across screens: a change still being saved stays in line, and its
  // failure is still here on the way back.
  const rights = new Rights(
    { get: (bot) => bots.get(bot), update: (spec) => bots.update(spec) },
    ({ error }) => showError(error),
  );
</script>

<script lang="ts">
  import { untrack } from "svelte";
  import { router } from "../../lib/router/router.svelte";
  import { session } from "../../lib/stores";
  import {
    Avatar, Button, Chip, confirm, EmptyState, errorText, Page, Spinner,
  } from "../../lib/ui";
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

<Page title={t("title")} back="/bots">
  {#if session.info && !allowed}
    <EmptyState title={t("unsupported")} />
  {:else if !bots.loaded || !session.info}
    <Spinner />
  {:else if sorted.length === 0}
    <EmptyState title={t("none")} />
  {:else}
    {#each rights.failures.filter((f) => sorted.includes(f.bot)) as failure (`${failure.bot} ${failure.right}`)}
      <div class="failure" role="alert">
        <span>{failureText(failure)}</span>
        <Button variant="ghost" small onclick={() => rights.dismiss(failure)}>{t("hide")}</Button>
      </div>
    {/each}

    <div class="wide">
      <table aria-label={t("title")}>
        <thead>
          <tr>
            <th scope="col">{t("tool")}</th>
            <th scope="col">{t("all")}</th>
            {#each sorted as bot (bot)}
              {@const details = rights.details[bot]}
              <th scope="col">
                <a href="/bots/{bot}" onclick={router.follow}>
                  <Avatar {bot} size={28} />
                  <span>{bot}</span>
                </a>
                {#if details}
                  <small class="muted" title={botText(`policy_${details.spec.policy}`)}>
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
              <td>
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
            <td></td>
            {@render boxes("create_bots")}
          </tr>
        </tbody>
      </table>
    </div>

    <p class="muted">{t("note_new")}</p>
    <p class="muted">{t("note_call")}</p>
  {/if}
</Page>

<style>
  .failure {
    display: flex;
    align-items: center;
    gap: var(--v-space-3);
    padding: var(--v-space-2) var(--v-space-3);
    border: 1px solid var(--v-danger);
    border-radius: var(--v-radius-sm);
    color: var(--v-danger);
  }
  .failure span {
    flex: 1;
    min-width: 0;
    overflow-wrap: anywhere;
  }
  /* Only the table scrolls sideways, never the page. */
  .wide {
    flex-shrink: 0;
    min-width: 0;
    overflow-x: auto;
    border: 1px solid var(--v-border);
    border-radius: var(--v-radius-sm);
  }
  table {
    width: 100%;
    border-collapse: separate;
    border-spacing: 0;
  }
  th,
  td {
    min-width: var(--v-touch);
    padding: var(--v-space-1) var(--v-space-2);
    border-bottom: 1px solid var(--v-border);
    text-align: center;
  }
  tr > th:first-child {
    position: sticky;
    left: 0;
    z-index: 1;
    width: 9rem;
    min-width: 9rem;
    max-width: 9rem;
    border-right: 1px solid var(--v-border);
    background: var(--v-surface);
    text-align: left;
    font-weight: 400;
  }
  thead th {
    vertical-align: bottom;
    font-size: var(--v-text-sm);
  }
  .apart th,
  .apart td {
    border-top: 3px solid var(--v-border);
    border-bottom: 0;
  }
  a {
    display: flex;
    flex-direction: column;
    align-items: center;
    min-width: 4rem;
    max-width: 8rem;
    min-height: var(--v-touch);
    margin: 0 auto;
    color: inherit;
    overflow-wrap: anywhere;
    text-decoration: none;
  }
  small {
    display: block;
    font-weight: 400;
  }
  label {
    display: grid;
    place-items: center;
    min-width: var(--v-touch);
    min-height: var(--v-touch);
    cursor: pointer;
  }
  input {
    width: 18px;
    height: 18px;
    margin: 0;
    accent-color: var(--v-accent);
  }
</style>
