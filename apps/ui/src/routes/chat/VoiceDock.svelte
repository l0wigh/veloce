<script lang="ts">
  import type { CallProblem } from "../../lib/voice/types";
  import { t } from "./voiceMessages";

  // Above the prompt: what went wrong with the voice, and what to do about it.
  let {
    problem,
    detail,
    onretry,
    onsettings,
  }: {
    problem: CallProblem | null;
    /** What the engine said, maybe empty. */
    detail: string;
    onretry: () => void;
    onsettings: () => void;
  } = $props();

  const action = $derived(
    problem === "no_engine"
      ? { label: t("install"), run: onsettings }
      : problem === "engine_broken"
        ? { label: t("switch_engine"), run: onsettings }
        : {
            label: t(problem === "disconnected" ? "reconnect" : problem === "elsewhere" ? "take_back" : "retry"),
            run: onretry,
          },
  );
</script>

{#if problem}
  <div class="dock" class:warn={problem === "no_engine" || problem === "elsewhere"}>
    <div class="text" role="alert">
      <strong>{t(problem)}</strong>
      <span>{t(`${problem}_help`)}</span>
      {#if problem === "engine_broken" && detail}<span class="detail">{detail}</span>{/if}
    </div>
    <div class="actions">
      {#if problem === "engine_broken"}
        <button type="button" onclick={onretry}>{t("retry")}</button>
      {/if}
      <button type="button" class="main" onclick={action.run}>{action.label}</button>
    </div>
  </div>
{/if}

<style>
  .dock {
    --tone: var(--danger-text);
    --edge: var(--danger-border);
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    width: 100%;
    padding: 10px 12px;
    border: 1px solid var(--edge);
    border-radius: var(--radius-md);
    background: var(--danger-soft);
  }
  .warn {
    --tone: var(--warn-text);
    --edge: var(--warn-border);
    background: var(--accent-warn-soft);
  }
  .text {
    display: flex;
    flex: 1 1 200px;
    flex-direction: column;
    min-width: 0;
    color: var(--text-2);
    font-size: var(--text-xs);
    overflow-wrap: anywhere;
  }
  strong {
    color: var(--tone);
    font-size: var(--text-sm);
  }
  .detail {
    font-family: var(--font-mono);
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
  }
  button {
    min-height: var(--touch);
    padding: 0 13px;
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-sm);
    background: var(--canvas);
    color: var(--text-1);
    font-size: var(--text-sm);
    font-weight: 500;
    cursor: pointer;
  }
  .main {
    border-color: var(--edge);
    color: var(--tone);
  }
  @media (max-width: 640px) {
    button {
      min-height: 44px;
    }
  }
</style>
