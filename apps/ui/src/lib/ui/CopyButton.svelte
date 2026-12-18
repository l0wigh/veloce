<script lang="ts">
  import { onDestroy } from "svelte";
  import Button from "./Button.svelte";
  import Icon from "./Icon.svelte";
  import { t } from "./messages";
  import { showError } from "./toast.svelte";

  /** A compact "Copy" key for a block of code or a diff: it says "Copied" a moment. */
  let { text }: { text: string } = $props();

  let copied = $state(false);
  let timer: ReturnType<typeof setTimeout> | undefined;
  onDestroy(() => clearTimeout(timer));

  async function copy() {
    try {
      await navigator.clipboard.writeText(text);
    } catch (e) {
      showError(e);
      return;
    }
    copied = true;
    clearTimeout(timer);
    timer = setTimeout(() => (copied = false), 1500);
  }
</script>

<Button small onclick={copy}>
  {#if copied}<span class="ok"><Icon name="check" size={12} /></span>{/if}
  {copied ? t("copied") : t("copy")}
</Button>

<style>
  .ok {
    display: flex;
    color: var(--accent);
  }
</style>
