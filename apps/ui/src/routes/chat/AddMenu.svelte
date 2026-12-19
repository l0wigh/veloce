<script lang="ts">
  import { PixelIcon } from "../../lib/ui";
  import { t } from "./messages";
  import PopupMenu from "./PopupMenu.svelte";

  /** The ways to add something to the message: the ones that exist today. */
  let {
    onattach,
    onclose,
    plan,
    ontoggleplan,
  }: {
    onattach: () => void;
    onclose: () => void;
    /** Plan mode on or off; `undefined` when this server cannot switch it. */
    plan?: boolean;
    ontoggleplan: () => void;
  } = $props();
</script>

<PopupMenu label={t("add")} {onclose}>
  <div class="items">
    <button type="button" class="item" onclick={onattach}>
      <PixelIcon name="clip" />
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
        <span class="tick" aria-hidden="true">{plan ? "✓" : ""}</span>
        {t("plan_menu")}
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
    border-radius: 7px;
    background: none;
    color: var(--text-1);
    font-size: var(--text-ui);
    text-align: left;
    cursor: pointer;
  }
  .item:hover {
    background: var(--card-hover);
  }
  /* The width of an icon, so the labels line up. */
  .tick {
    width: 16px;
    text-align: center;
    color: var(--accent-text);
  }
  @media (pointer: coarse) {
    .item {
      min-height: var(--touch);
    }
  }
</style>
