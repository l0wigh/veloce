<script lang="ts">
  import { Icon, Markdown } from "../../lib/ui";
  import type { SentFile } from "../../lib/stores/transcript";
  import MessageActions from "./MessageActions.svelte";
  import { t } from "./messages";
  import UserFiles from "./UserFiles.svelte";
  import { t as voice } from "./voiceMessages";

  /** What the user wrote, flat in the thread under their name, the files above the text. */
  let {
    text,
    files,
    spoken = false,
  }: { text: string; files?: SentFile[]; spoken?: boolean } = $props();
</script>

<strong class="author">
  {t("you")}
  {#if spoken}<span class="spoken"><Icon name="mic" size={12} />{voice("spoken")}</span>{/if}
</strong>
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
  .spoken {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    margin-left: var(--space-2);
    padding: 1px 6px;
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    color: var(--text-2);
    font-size: var(--text-2xs);
    font-weight: 500;
    vertical-align: middle;
  }
  .user {
    min-width: 0;
    font-size: var(--text-body);
    line-height: 1.62;
    overflow-wrap: anywhere;
  }
</style>
