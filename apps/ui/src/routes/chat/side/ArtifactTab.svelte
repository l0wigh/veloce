<script lang="ts">
  import { installed } from "../../../lib/pwa";
  import { Button } from "../../../lib/ui";
  import { visible } from "../../permissions/visible";
  import Choice from "./Choice.svelte";
  import type { Page } from "./derive";
  import { t } from "./messages";

  let { pages, target, onpick }: { pages: Page[]; target?: string; onpick: (callId: string) => void } = $props();

  const page = $derived(pages.find((p) => p.versions.some((v) => v.callId === target)) ?? pages[pages.length - 1]);
  const newest = $derived(page.versions[page.versions.length - 1]);
  const artifact = $derived(page.versions.find((v) => v.callId === target) ?? newest);
  const url = $derived(`/api/artifacts/${artifact.id}`);
  let frame: HTMLIFrameElement | undefined = $state();
  const app = installed();
</script>

<div class="tab">
  <div class="bar">
    {#if pages.length > 1}
      <Choice
        label={t("pages")}
        value={newest.callId}
        options={pages.map((p) => ({ value: p.versions[p.versions.length - 1].callId, label: visible(p.name) }))}
        onchoose={onpick}
      />
    {:else}
      <strong>{visible(page.name)}</strong>
    {/if}
    {#if page.versions.length > 1}
      <Choice
        label={t("version")}
        value={artifact.callId}
        options={page.versions.map((v) => ({ value: v.callId, label: t("version_n", { n: v.version }) }))}
        onchoose={onpick}
      />
    {/if}
    <span class="keys">
      <Button small onclick={() => void frame?.requestFullscreen()}>{t("fullscreen")}</Button>
      <!-- In the installed application, the tab opens in a browser that is not paired. -->
      {#if !app}<Button small href={url} target="_blank" rel="noopener">{t("open")}</Button>{/if}
      <Button small href={`${url}?download=1`}>{t("download")}</Button>
    </span>
  </div>
  {#if artifact !== newest}<p>{t("page_old", { n: newest.version })}</p>{/if}
  <!-- As in ArtifactCard: scripts without an origin, so that the page cannot reach the interface.
    A new frame for each version: nothing of the one before is left in it. -->
  {#key artifact.id}
    <iframe
      bind:this={frame}
      title={t("page_frame", { name: artifact.name })}
      sandbox="allow-scripts"
      src={url}
      loading="lazy"
    ></iframe>
  {/key}
</div>

<style>
  .tab {
    display: flex;
    flex-direction: column;
    height: 100%;
  }
  .bar {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    flex-shrink: 0;
    gap: var(--space-2);
    padding: var(--space-2) var(--space-3);
    border-bottom: 1px solid var(--border);
    background: var(--surface);
  }
  strong {
    min-width: 0;
    font-size: var(--text-sm);
    font-weight: 600;
    overflow-wrap: anywhere;
  }
  .keys {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    margin-left: auto;
  }
  p {
    margin: 0;
    padding: var(--space-2) var(--space-3);
    color: var(--text-2);
    font-size: var(--text-xs);
  }
  iframe {
    display: block;
    flex: 1;
    width: 100%;
    min-height: 240px;
    border: 0;
    /* A page without a background is made for a white one, whatever the theme. */
    background: var(--tile-light-bg);
  }
</style>
