<script lang="ts">
  import { Icon } from "../../lib/ui";
  import { t } from "./messages";
  import PopupMenu from "./PopupMenu.svelte";

  /** The ways to add something to the message: the ones that exist today. */
  let {
    onattach,
    onclose,
  }: { onattach: () => void; onclose: () => void } = $props();
</script>

<PopupMenu label={t("add")} {onclose}>
  <div class="items">
    <button type="button" class="item" onclick={onattach}>
      <Icon name="paperclip" size={18} />
      {t("attach")}
    </button>
  </div>
</PopupMenu>

<style>
  .items {
    display: flex;
    flex-direction: column;
    padding: var(--space-1);
  }
  .item {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    min-height: var(--touch);
    padding: 0 var(--space-3);
    border: 0;
    border-radius: var(--radius-sm);
    background: none;
    color: var(--text-1);
    font-size: var(--text-md);
    text-align: left;
    cursor: pointer;
  }
  .item:hover {
    background: var(--surface-3);
  }
</style>
