<script lang="ts">
  import { Icon } from "../../lib/ui";
  import { t } from "./messages";
  import PopupMenu from "./PopupMenu.svelte";

  /** The ways to add something to the message: the ones that exist today. */
  let {
    onattach,
    onclose,
    plan,
    ontoggleplan,
    copilot,
    ontogglecopilot,
    goal,
    ongoal,
  }: {
    onattach: () => void;
    onclose: () => void;
    /** Plan mode on or off; `undefined` when this server cannot switch it. */
    plan?: boolean;
    ontoggleplan: () => void;
    /** Copilot mode, likewise. */
    copilot?: boolean;
    ontogglecopilot: () => void;
    /** Can start a goal now; `undefined` when this server has none. */
    goal?: boolean;
    ongoal: () => void;
  } = $props();
</script>

<PopupMenu label={t("add_menu")} {onclose}>
  <div class="items">
    <button type="button" class="item" onclick={onattach}>
      <Icon name="clip" />
      {t("attach")}
    </button>
    {#if plan !== undefined}
      <button
        type="button"
        class="item"
        role="menuitemcheckbox"
        aria-checked={plan}
        onclick={ontoggleplan}
      >
        <span class="glyph"><Icon name="plan" /></span>
        {t("plan_menu")}
        {#if plan}<span class="tick" aria-hidden="true"><Icon name="check" /></span>{/if}
      </button>
    {/if}
    {#if copilot !== undefined}
      <button
        type="button"
        class="item"
        role="menuitemcheckbox"
        aria-checked={copilot}
        onclick={ontogglecopilot}
      >
        <span class="glyph"><Icon name="copilot" /></span>
        {t("copilot_menu")}
        {#if copilot}<span class="tick" aria-hidden="true"><Icon name="check" /></span>{/if}
      </button>
    {/if}
    {#if goal !== undefined}
      <button type="button" class="item" disabled={!goal} onclick={ongoal}>
        <span class="glyph"><Icon name="goal" /></span>
        {t("goal_menu")}
      </button>
    {/if}
  </div>
</PopupMenu>

<style>
  .items {
    display: flex;
    flex-direction: column;
    gap: var(--space-hair);
  }
  .item {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    min-height: var(--disc-height);
    padding: 6px var(--space-2);
    border: 0;
    border-radius: var(--radius-sm);
    background: none;
    color: var(--text-1);
    font-size: var(--text-ui);
    text-align: left;
    cursor: pointer;
  }
  @media (hover: hover) and (pointer: fine) {
    .item:hover:not(:disabled) {
      background: var(--card-hover);
    }
  }
  .item:disabled {
    opacity: 0.5;
    cursor: default;
  }
  .glyph {
    display: inline-flex;
    width: 16px;
    justify-content: center;
    color: var(--accent-text);
  }
  /* Plan mode on: a tick at the end of the line. */
  .tick {
    display: inline-flex;
    margin-left: auto;
    color: var(--accent-text);
  }
  @media (pointer: coarse) {
    .item {
      min-height: var(--touch);
    }
  }
</style>
