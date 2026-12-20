<script lang="ts">
  import { tick } from "svelte";
  import { attachmentUrl } from "../../lib/files/upload";
  import { ImageViewer } from "../../lib/ui";
  import { giveFocusBack, useGallery } from "./gallery";
  import { t } from "./messages";
  import type { Shown } from "./shown";

  /** An image that a bot showed: in the thread, not folded in a tool card. */
  let { image }: { image: Shown } = $props();

  /** The cache was emptied since: said, as for the files of the human. */
  let gone = $state(false);
  // In the thread, its gallery opens the viewer; elsewhere, this image alone.
  const gallery = useGallery();
  let alone = $state(false);
  let opener: HTMLElement | undefined;
  function close(shown: string) {
    alone = false;
    void tick().then(() => giveFocusBack(shown, opener));
  }
</script>

<figure>
  {#if gone}
    <p class="gone">{t("image_gone")}</p>
  {:else}
    <button
      type="button"
      aria-label={t("open_image", { name: image.name })}
      data-image={image.id}
      onclick={(e) => {
        opener = e.currentTarget;
        if (gallery) gallery.open(image.id, e.currentTarget);
        else alone = true;
      }}
    >
      <img src={attachmentUrl(image.id)} alt={image.caption ?? image.name} onerror={() => (gone = true)} />
    </button>
  {/if}
  {#if image.caption}<figcaption>{image.caption}</figcaption>{/if}
</figure>

{#if alone}
  <ImageViewer images={[image]} start={image.id} onclose={close} />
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
</style>
