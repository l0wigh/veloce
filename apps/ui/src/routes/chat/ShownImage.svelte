<script lang="ts">
  import { tick } from "svelte";
  import { attachmentUrl } from "../../lib/files/upload";
  import { Modal } from "../../lib/ui";
  import { t } from "./messages";
  import type { Shown } from "./shown";

  /** An image that a bot showed: in the thread, not folded in a tool card. */
  let { image }: { image: Shown } = $props();

  /** The cache was emptied since: said, as for the files of the human. */
  let gone = $state(false);
  let open = $state(false);
  let opener: HTMLElement | undefined;
  function close() {
    open = false;
    void tick().then(() => opener?.focus());
  }
</script>

<figure>
  {#if gone}
    <p class="gone">{t("image_gone")}</p>
  {:else}
    <button
      type="button"
      aria-label={t("open_image", { name: image.name })}
      onclick={(e) => {
        opener = e.currentTarget;
        open = true;
      }}
    >
      <img src={attachmentUrl(image.id)} alt={image.caption ?? image.name} onerror={() => (gone = true)} />
    </button>
  {/if}
  {#if image.caption}<figcaption>{image.caption}</figcaption>{/if}
</figure>

{#if open}
  <Modal title={image.name} wide onclose={close}>
    <img class="full" src={attachmentUrl(image.id)} alt={image.caption ?? image.name} />
  </Modal>
{/if}

<style>
  figure {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: var(--space-1);
    min-width: 0;
    margin: 0;
  }
  button {
    max-width: 100%;
    padding: 0;
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--recessed);
    overflow: hidden;
    cursor: zoom-in;
  }
  img {
    display: block;
    max-width: 100%;
    height: auto;
    max-height: 60dvh;
  }
  figcaption {
    color: var(--text-2);
    font-size: var(--text-sm);
    overflow-wrap: anywhere;
  }
  .gone {
    margin: 0;
    padding: var(--space-2) var(--space-3);
    border-radius: var(--radius-sm);
    background: var(--danger-soft);
    color: var(--danger);
    font-size: var(--text-sm);
  }
  .full {
    display: block;
    max-width: 100%;
    max-height: 70dvh;
    margin: 0 auto;
  }
</style>
