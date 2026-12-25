<script lang="ts">
  import { Markdown } from "../../lib/ui";
  import type { SentFile } from "../../lib/stores/transcript";
  import MessageActions from "./MessageActions.svelte";
  import { t } from "./messages";
  import UserFiles from "./UserFiles.svelte";

  /** What the user wrote, flat in the thread under their name, the files above the text. */
  let { text, files }: { text: string; files?: SentFile[] } = $props();
</script>

<strong class="author">{t("you")}</strong>
{#if files}<UserFiles {files} />{/if}
{#if text}
  <div class="user"><Markdown source={text} copy mentions /></div>
  <MessageActions {text} />
{/if}

<style>
  .author {
    font-size: var(--text-sm);
    font-weight: 600;
  }
  .user {
    min-width: 0;
    font-size: var(--text-body);
    line-height: 1.62;
    overflow-wrap: anywhere;
  }
</style>
