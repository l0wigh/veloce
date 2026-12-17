<script lang="ts">
  import { attachmentUrl } from "../../lib/files/upload";
  import { drafts as draftFiles } from "../../lib/stores";
  import type { DraftFile } from "../../lib/stores/drafts.svelte";
  import { Icon, Spinner } from "../../lib/ui";
  import { fileSize } from "./format";
  import { t } from "./messages";

  /** The files of the message being written, with the progress of their upload. */
  let { id, files, sending }: { id: number; files: DraftFile[]; sending: boolean } = $props();
</script>

<ul class="files" aria-label={t("attached")}>
  {#each files as file (file.key)}
    <li class:failed={file.error}>
      {#if file.image && file.id}
        <img src={attachmentUrl(file.id)} alt="" />
      {:else if !file.id && !file.error}
        <Spinner size={16} />
      {:else}
        <Icon name="file" />
      {/if}
      <span class="meta">
        <span class="name">{file.name}</span>
        {#if file.error}
          <small role="alert">{t(`upload_${file.error}`)}</small>
        {:else if file.id}
          <small>{fileSize(file.size)}</small>
        {:else}
          <progress
            max="1"
            value={file.progress}
            aria-label={t("uploading", {
              name: file.name,
              percent: Math.round(file.progress * 100),
            })}
          ></progress>
        {/if}
      </span>
      <button
        type="button"
        class="remove"
        aria-label={t("remove_file", { name: file.name })}
        title={t("remove_file", { name: file.name })}
        disabled={sending}
        onclick={() => draftFiles.remove(id, [file.key])}
      >
        <Icon name="close" size={14} />
      </button>
    </li>
  {/each}
</ul>

<style>
  .files {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
    max-height: 132px;
    overflow-y: auto;
    margin: 0;
    padding: 0;
    list-style: none;
  }
  li {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    max-width: 100%;
    padding: var(--space-1);
    padding-left: var(--space-2);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--recessed);
    font-size: var(--text-sm);
  }
  img {
    width: 40px;
    height: 40px;
    border-radius: var(--radius-sm);
    object-fit: cover;
  }
  .failed {
    background: var(--danger-soft);
    color: var(--danger);
  }
  .meta {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }
  .name {
    max-width: 180px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  progress {
    width: 100%;
    height: 4px;
    accent-color: var(--accent);
  }
  .remove {
    display: grid;
    place-items: center;
    flex-shrink: 0;
    width: var(--touch-sm);
    height: var(--touch-sm);
    padding: 0;
    border: 0;
    border-radius: var(--radius-md);
    background: none;
    color: var(--text-2);
    cursor: pointer;
  }
</style>
