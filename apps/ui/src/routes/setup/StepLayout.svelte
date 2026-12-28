<script lang="ts">
  // A step: its title, its content that scrolls, and the bar at the bottom.
  import type { Snippet } from "svelte";
  import { Button, Icon } from "../../lib/ui";
  import { flow, type Step } from "./flow.svelte";
  import { focused } from "./focus";
  import { t } from "./messages";
  import { net } from "./net.svelte";

  let {
    title,
    lead,
    narrow = false,
    back,
    nextLabel,
    onnext,
    disabled = false,
    busy = false,
    children,
  }: {
    title: string;
    lead?: string;
    narrow?: boolean;
    back: Step | "welcome";
    nextLabel?: string;
    /** Absent: this step has no "Continue" key. */
    onnext?: () => void;
    disabled?: boolean;
    busy?: boolean;
    children: Snippet;
  } = $props();
</script>

<div class="body">
  <div class="column" class:narrow>
    <div class="head">
      <h1 tabindex="-1" {@attach focused}>{title}</h1>
      {#if lead}<p class="muted">{lead}</p>{/if}
    </div>
    {@render children()}
  </div>
</div>
<footer>
  <div class="bar">
    <Button onclick={() => flow.go(back)}><Icon name="back" />{t("back")}</Button>
    <div class="right">
      <Button onclick={() => flow.leave()}>{t("later")}</Button>
      {#if onnext}
        <Button variant={disabled ? "standard" : "primary"} {busy} disabled={disabled || !net.ok} onclick={onnext}>
          {nextLabel ?? t("next")}
        </Button>
      {/if}
    </div>
  </div>
</footer>

<style>
  .body {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding: 32px 24px;
  }
  .column {
    display: flex;
    flex-direction: column;
    gap: 20px;
    width: 100%;
    max-width: 680px;
    margin: 0 auto;
  }
  .narrow {
    max-width: 480px;
  }
  .head {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  h1 {
    font-size: 24px;
    line-height: 1.25;
    outline: none;
  }
  footer {
    flex-shrink: 0;
    padding: 12px 24px max(12px, env(safe-area-inset-bottom, 0px));
    border-top: var(--hairline) solid var(--border);
    background: var(--canvas);
  }
  .bar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    max-width: 680px;
    margin: 0 auto;
  }
  .right {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    margin-left: auto;
    gap: var(--space-2);
  }
  @media (max-width: 799px) {
    .body {
      padding: 20px 16px;
    }
    h1 {
      font-size: 20px;
    }
    footer {
      padding: 10px 16px max(10px, env(safe-area-inset-bottom, 0px));
    }
  }
</style>
