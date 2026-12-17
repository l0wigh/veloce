<script lang="ts">
  import { Button, PixelIcon, showError } from "../../lib/ui";
  import { t } from "./messages";

  /** The keys under a reply. Only what exists today: copying its text. */
  let { text }: { text: string } = $props();

  let copied = $state(false);
  let timer: ReturnType<typeof setTimeout> | undefined;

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

<div class="actions">
  <Button
    square
    aria-label={copied ? t("copied") : t("copy")}
    title={copied ? t("copied") : t("copy")}
    onclick={copy}
  >
    <PixelIcon name={copied ? "ok" : "copy"} />
  </Button>
</div>

<style>
  .actions {
    display: flex;
    align-items: center;
    gap: var(--space-2);
  }
</style>
