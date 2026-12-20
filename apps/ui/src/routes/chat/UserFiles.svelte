<script lang="ts">
  import { tick } from "svelte";
  import { attachmentUrl } from "../../lib/files/upload";
  import type { SentFile } from "../../lib/stores/transcript";
  import { Icon, ImageViewer } from "../../lib/ui";
  import { giveFocusBack, useGallery } from "./gallery";
  import { fileSize } from "./format";
  import { t } from "./messages";

  let { files }: { files: SentFile[] } = $props();

  /** Deleted from the server since the history was read. */
  let gone = $state<string[]>([]);
  // In the thread, its gallery opens the viewer; elsewhere, this image alone.
  const gallery = useGallery();
  let alone = $state.raw<SentFile | null>(null);
  let opener: HTMLElement | undefined;
  function close(shown: string) {
    alone = null;
    // Nothing behind a modal dialog takes the focus: wait until it is gone.
    void tick().then(() => giveFocusBack(shown, opener));
  }
</script>

<ul aria-label={t("attached")}>
  {#each files as file, i (i)}
    {@const missing = file.missing || (file.id !== undefined && gone.includes(file.id))}
    <li>
      {#if file.image && file.id && !missing}
        <button
          type="button"
          aria-label={t("open_image", { name: file.name })}
          data-image={file.id}
          onclick={(e) => {
            opener = e.currentTarget;
            if (gallery) gallery.open(file.id!, e.currentTarget);
            else alone = file;
          }}
        >
          <img src={attachmentUrl(file.id)} alt={file.name} onerror={() => gone.push(file.id!)} />
        </button>
      {:else}
        <svelte:element
          this={file.id && !missing ? "a" : "span"}
          class="chip"
          class:missing
          href={file.id && !missing ? attachmentUrl(file.id, file.name) : undefined}
          download={file.id && !missing ? file.name : undefined}
        >
          <Icon name="file" size={16} />
          <span class="name">{file.name}</span>
          {#if missing}
            <small>{t("file_missing")}</small>
          {:else if file.size !== undefined}
            <small class="muted">{fileSize(file.size)}</small>
          {/if}
        </svelte:element>
      {/if}
    </li>
  {/each}
</ul>

{#if alone?.id}
  <ImageViewer images={[{ id: alone.id, name: alone.name }]} start={alone.id} onclose={close} />
{/if}

<style>
  ul {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    align-self: flex-end;
    gap: var(--space-2);
    max-width: var(--message-max);
    /* Stays with the text below. */
    margin: 0 0 calc(-1 * var(--space-2));
    padding: 0;
    list-style: none;
  }
  li {
    display: flex;
    min-width: 0;
  }
  button {
    padding: 0;
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    background: none;
    overflow: hidden;
    cursor: zoom-in;
  }
  button img {
    display: block;
    min-width: 48px;
    max-width: 240px;
    height: 120px;
    object-fit: cover;
  }
  .chip {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: var(--space-2);
    padding: var(--space-2) var(--space-3);
    border-radius: var(--radius-sm);
    background: var(--recessed);
    font-size: var(--text-sm);
  }
  a.chip {
    color: inherit;
    text-decoration: none;
  }
  a.chip .name {
    text-decoration: underline;
  }
  .name {
    overflow-wrap: anywhere;
  }
  .missing {
    background: var(--danger-soft);
    color: var(--danger);
  }
</style>
