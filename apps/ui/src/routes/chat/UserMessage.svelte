<script lang="ts">
  import { Markdown } from "../../lib/ui";
  import type { SentFile } from "../../lib/stores/transcript";
  import MessageActions from "./MessageActions.svelte";
  import UserFiles from "./UserFiles.svelte";

  /** What the user wrote: a bubble on the right, the files above it. */
  let { text, files }: { text: string; files?: SentFile[] } = $props();
</script>

{#if files}<UserFiles {files} />{/if}
{#if text}
  <div class="user"><Markdown source={text} copy mentions /></div>
  <MessageActions {text} end />
{/if}

<style>
  .user {
    align-self: flex-end;
    width: fit-content;
    max-width: var(--message-max);
    padding: 10px 13px;
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
    background: var(--card);
    font-size: var(--text-body);
    line-height: 1.52;
    overflow-wrap: anywhere;
    min-width: 0;
  }
</style>
