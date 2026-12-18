<script lang="ts">
  import { Button, PixelIcon, showError } from "../../lib/ui";
  import { t } from "./messages";

  /** The keys under a reply. Only what exists today: copying its text. */
  let { text, end = false }: { text: string; end?: boolean } = $props();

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

<div class="actions" class:end>
  <Button
    icon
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
    gap: 6px;
  }
  .end {
    align-self: flex-end;
    /* The invisible 40px tap area of the key must not push the column wider. */
    padding-right: 3px;
  }
</style>
