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
  @media (pointer: coarse) {
    .item {
      min-height: var(--touch);
    }
  }
</style>
