<script lang="ts">
  import { attachmentUrl } from "../../lib/files/upload";
  import { Button, Icon } from "../../lib/ui";
  import { t } from "./messages";
  import type { Shown } from "./shown";

  /** A file that a bot sent: a card with a key to download it, in the thread. */
  let { file }: { file: Shown } = $props();
</script>

<section class="file" aria-label={t("sent_file")}>
  <Icon name="file" size={20} />
  <div class="text">
    <span class="name">{file.name}</span>
    {#if file.caption}<span class="caption">{file.caption}</span>{/if}
  </div>
  <Button
    href={attachmentUrl(file.id, file.name)}
    download={file.name}
    aria-label={t("sent_file_download_label", { name: file.name })}
  >
    {t("sent_file_download")}
  </Button>
</section>

<style>
  .file {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    max-width: 100%;
    min-width: 0;
    box-sizing: border-box;
    padding: var(--space-2) var(--space-3);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--recessed);
    font-size: var(--text-sm);
  }
  .text {
    display: flex;
    flex: 1;
    flex-direction: column;
    min-width: 0;
  }
  .name {
    font-weight: 600;
    overflow-wrap: anywhere;
  }
  .caption {
    color: var(--text-2);
    overflow-wrap: anywhere;
  }
  .file > :global(a) {
    flex: none;
  }
</style>
