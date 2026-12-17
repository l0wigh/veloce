<script lang="ts">
  import type { SentFile } from "../../lib/stores/transcript";
  import UserFiles from "./UserFiles.svelte";

  /** What the user wrote: a bubble on the right, the files above it. */
  let { text, files }: { text: string; files?: SentFile[] } = $props();
</script>

{#if files}<UserFiles {files} />{/if}
{#if text}<div class="user">{text}</div>{/if}

<style>
  .user {
    align-self: flex-end;
    width: fit-content;
    max-width: var(--message-max);
    padding: var(--space-2) var(--space-3);
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
    background: var(--surface-2);
    font-size: var(--text-md);
    line-height: 1.5;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
</style>
