<script lang="ts">
  import { installed } from "../../lib/pwa";
  import { Button, Icon } from "../../lib/ui";
  import { t } from "./messages";
  import type { Artifact } from "./shown";
  import { sideLink } from "./sideLink";

  /**
   * A page that a bot showed. It runs in a frame that has no origin of its own
   * to speak of: `allow-scripts` without `allow-same-origin`, so that it cannot
   * reach the interface, its cookie or its storage. `src`, not `srcdoc`.
   */
  let { artifact, callId }: { artifact: Artifact; callId: string } = $props();

  const side = sideLink();

  const url = $derived(`/api/artifacts/${artifact.id}`);
  const replaced = $derived(artifact.version < artifact.latest);
  /** An older version stays folded, unless the human opens it. */
  let unfolded = $state(false);
  const folded = $derived(replaced && !unfolded);
  let frame: HTMLIFrameElement | undefined = $state();
  const app = installed();
</script>

<section class="artifact" class:replaced>
  <header>
    <span class="name">{artifact.name}</span>
    <span class="version">{t("artifact_version", { n: artifact.version })}</span>
    {#if replaced}<span class="note">{t("artifact_replaced", { n: artifact.latest })}</span>{/if}
    <span class="keys">
      {#if side}
        <Button small onclick={() => side("artifact", callId)}><Icon name="panel" />{t("side_open")}</Button>
      {/if}
      {#if replaced}
        <Button small onclick={() => (unfolded = !unfolded)}>
          {unfolded ? t("artifact_hide") : t("artifact_show")}
        </Button>
      {/if}
      <Button small disabled={folded} onclick={() => void frame?.requestFullscreen()}>
        {t("artifact_fullscreen")}
      </Button>
      <!-- In the installed application, the tab opens in a browser that is not paired. -->
      {#if !app}<Button small href={url} target="_blank" rel="noopener">{t("artifact_open")}</Button>{/if}
      <Button small href={`${url}?download=1`}>{t("artifact_download")}</Button>
    </span>
  </header>
  {#if !folded}
    <iframe
      bind:this={frame}
      title={t("artifact_frame", { name: artifact.name })}
      sandbox="allow-scripts"
      src={url}
      loading="lazy"
    ></iframe>
  {/if}
</section>

<style>
  .artifact {
    min-width: 0;
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--canvas);
    overflow: hidden;
  }
  header {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2);
    padding: var(--space-2) var(--space-3);
    font-size: var(--text-sm);
  }
  .name {
    font-weight: 600;
    overflow-wrap: anywhere;
  }
  .version,
  .note {
    color: var(--text-2);
  }
  .keys {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-1);
    margin-inline-start: auto;
  }
  iframe {
    display: block;
    width: 100%;
    height: 420px;
    border: 0;
    border-top: 1px solid var(--border);
    background: #fff;
  }
</style>
