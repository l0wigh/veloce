<script lang="ts">
  import { tick } from "svelte";
  import { attachmentUrl } from "../../lib/files/upload";
  import type { SentFile } from "../../lib/stores/transcript";
  import { Icon, Modal } from "../../lib/ui";
  import { fileSize } from "./format";
  import { t } from "./messages";

  let { files }: { files: SentFile[] } = $props();

  /** Deleted from the server since the history was read. */
  let gone = $state<string[]>([]);
  let shown = $state.raw<SentFile | null>(null);
  // The preview leaves the page with its dialog: the focus is given back here.
  let opener: HTMLElement | undefined;
  function close() {
    shown = null;
    // Nothing behind a modal dialog takes the focus: wait until it is gone.
    void tick().then(() => opener?.focus());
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
          onclick={(e) => {
            opener = e.currentTarget;
            shown = file;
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

{#if shown?.id}
  <Modal title={shown.name} wide onclose={close}>
    <img class="full" src={attachmentUrl(shown.id)} alt={shown.name} />
  </Modal>
{/if}

<style>
  ul {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    align-self: flex-end;
    gap: var(--v-space-2);
    max-width: 94%;
    /* Stays with the text below. */
    margin: 0 0 calc(-1 * var(--v-space-2));
    padding: 0;
    list-style: none;
  }
  li {
    display: flex;
    min-width: 0;
  }
  button {
    padding: 0;
    border: 1px solid var(--v-border);
    border-radius: var(--v-radius-sm);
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
    gap: var(--v-space-2);
    padding: var(--v-space-2) var(--v-space-3);
    border-radius: var(--v-radius-sm);
    background: var(--v-surface-2);
    font-size: var(--v-text-sm);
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
    background: var(--v-danger-soft);
    color: var(--v-danger);
  }
  .full {
    display: block;
    max-width: 100%;
    max-height: 70dvh;
    margin: 0 auto;
  }
</style>
