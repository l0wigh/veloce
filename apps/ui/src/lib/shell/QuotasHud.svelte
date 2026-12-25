<script lang="ts">
  import { formatTime } from "../i18n";
  import { conversationProvider, highestUse, mostUsed, quotaTone } from "../quota";
  import type { QuotaStatus } from "../proto/QuotaStatus";
  import type { QuotaWindowKind } from "../proto/QuotaWindowKind";
  import { match } from "../router/match";
  import { router } from "../router/router.svelte";
  import { bots, chats, conversations, quotas } from "../stores";
  import Modal from "../ui/Modal.svelte";
  import QuotaGauge from "./QuotaGauge.svelte";
  import { t } from "./messages";

  let { place }: { place: "sidebar" | "mobile" | "drawer" } = $props();
  let open = $state(false);

  const providerName = (q: QuotaStatus) => {
    switch (q.kind) {
      case "claude_code":
        return t("quota_claude");
      case "opencode_go":
        return t("quota_opencode_go");
      case "mistral_vibe":
        return t("quota_mistral_vibe");
    }
  };
  const windowName = (kind: QuotaWindowKind) => {
    switch (kind) {
      case "five_hour":
        return t("quota_five_hour");
      case "weekly":
        return t("quota_weekly");
      case "monthly":
        return t("quota_monthly");
    }
  };

  // In a conversation, the limits of the provider that answers there, and no
  // gauge if it has none: another plan's percentage would mislead. Everywhere
  // else, the most used plan.
  const id = $derived(match("/c/:id", router.path)?.id);
  const focus = $derived.by(() => {
    if (id === undefined) return mostUsed(quotas.list);
    const c = conversations.get(Number(id)) ?? chats.views[Number(id)]?.conversation;
    const provider = c && conversationProvider(c, bots.providers);
    return quotas.list.find((q) => q.provider === provider);
  });
  const used = $derived(focus ? highestUse(focus) : null);
  const summary = $derived.by(() => {
    if (!focus) return "";
    const said = used === null ? t("quota_unavailable") : t("quota_used", { used: Math.round(used) });
    return `${providerName(focus)}, ${said}`;
  });
  const tone = $derived(quotaTone(used));
</script>

{#if focus}
  <div class={place}>
    <button
      type="button"
      class="quota-button"
      data-tone={tone}
      aria-label={t("quota_open", { summary })}
      title={summary}
      aria-haspopup="dialog"
      aria-expanded={open}
      onclick={() => (open = true)}
    >
      <span class="pixel-mark" aria-hidden="true"><i></i><i></i><i></i></span>
      {#if place !== "mobile" && used !== null}
        {@const window = {
          kind: "five_hour" as const,
          used_percent: used,
        }}
        <QuotaGauge {window} label={t("quotas")} compact />
      {/if}
      <span class="label">{t("quotas")}</span>
      <span class="summary">{summary}</span>
    </button>
  </div>
{/if}

{#if open}
  <Modal title={t("quotas")} onclose={() => (open = false)}>
    <div class="details">
      {#if quotas.list.length === 0}
        <p class="muted">{t("quota_unavailable")}</p>
      {/if}
      {#each quotas.list as q (q.provider)}
        <section aria-label={providerName(q)}>
          <header>
            <h3>{providerName(q)}</h3>
            {#if q.updated_at !== undefined}<span class="muted">{t("quota_updated", { date: formatTime(q.updated_at) })}</span>{/if}
          </header>
          {#if q.windows.length === 0}
            <p class="unavailable">{t("quota_unavailable")}</p>
          {:else}
            <ul>
              {#each q.windows as w (w.kind)}
                <li>
                  <div class="window-label">
                    <span>{windowName(w.kind)}</span>
                    {#if w.resets_at !== undefined}<span class="muted">{t("quota_resets", { date: formatTime(w.resets_at) })}</span>{/if}
                  </div>
                  <QuotaGauge window={w} label={windowName(w.kind)} />
                </li>
              {/each}
            </ul>
          {/if}
        </section>
      {/each}
      <p class="note muted">{t("quota_note")}</p>
    </div>
  </Modal>
{/if}

<style>
  .sidebar,
  .mobile {
    min-width: 0;
  }
  .mobile {
    display: none;
  }
  .quota-button {
    position: relative;
    display: flex;
    align-items: center;
    gap: var(--space-2);
    width: 100%;
    min-height: var(--touch-sm);
    padding: 5px var(--space-2);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--canvas);
    color: var(--text-1);
    font-size: var(--text-xs);
    text-align: left;
    cursor: pointer;
  }
  .label {
    font-weight: 600;
  }
  .summary {
    flex: 1;
    overflow: hidden;
    color: var(--text-2);
    font-family: var(--font-mono);
    font-variant-numeric: tabular-nums;
    text-align: right;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .pixel-mark {
    display: flex;
    align-items: flex-end;
    gap: 2px;
    width: 14px;
    height: 14px;
    flex: none;
    color: var(--accent);
  }
  [data-tone="warn"] .pixel-mark {
    color: var(--text-1);
  }
  [data-tone="danger"] .pixel-mark {
    color: var(--danger);
  }
  [data-tone="unavailable"] .pixel-mark {
    color: var(--text-2);
  }
  .pixel-mark i {
    display: block;
    width: 3px;
    background: currentColor;
    box-shadow: 0 -2px 0 color-mix(in srgb, currentColor 35%, transparent);
  }
  .pixel-mark i:nth-child(1) { height: 5px; }
  .pixel-mark i:nth-child(2) { height: 9px; }
  .pixel-mark i:nth-child(3) { height: 13px; }
  /* The gauge says it all; without a reading, the words stay. */
  .sidebar .label,
  .drawer .label,
  .drawer .quota-button:not([data-tone="unavailable"]) .summary,
  .sidebar .quota-button:not([data-tone="unavailable"]) .summary {
    display: none;
  }
  .drawer .quota-button,
  .sidebar .quota-button {
    justify-content: space-between;
  }
  .details {
    display: flex;
    flex-direction: column;
    gap: var(--space-5);
  }
  section {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }
  header,
  .window-label {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: var(--space-3);
  }
  header {
    flex-wrap: wrap;
  }
  h3 {
    font-size: var(--text-md);
  }
  header span,
  .window-label .muted,
  .note {
    font-size: var(--text-xs);
  }
  ul {
    display: flex;
    flex-direction: column;
    gap: var(--space-4);
    margin: 0;
    padding: 0;
    list-style: none;
  }
  li {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }
  .window-label {
    font-size: var(--text-sm);
  }
  .unavailable {
    color: var(--text-2);
    font-style: italic;
  }
  .note {
    padding-top: var(--space-3);
    border-top: 1px solid var(--border);
  }
  @media (max-width: 799px) {
    .sidebar {
      display: none;
    }
    .mobile {
      display: block;
      flex: none;
    }
    .mobile .quota-button {
      width: 36px;
      min-height: 36px;
      justify-content: center;
      padding: 0;
      border-radius: var(--radius-sm);
    }
    /* The key is 36px, its tap area more. */
    .mobile .quota-button::after {
      position: absolute;
      inset: -4px;
      content: "";
    }
    .mobile .label,
    .mobile .summary {
      position: absolute;
      width: 1px;
      height: 1px;
      overflow: hidden;
      clip-path: inset(50%);
      white-space: nowrap;
    }
  }
</style>
