<script lang="ts">
  import { router } from "../router/router.svelte";
  import Icon from "../ui/Icon.svelte";
  import { t } from "./messages";

  let {
    activeIndex,
    overviewAlert,
    discussionAlert,
  }: {
    activeIndex: number;
    overviewAlert: boolean;
    discussionAlert: boolean;
  } = $props();

  const tabs = [
    { id: "overview", href: "/overview", icon: "overview" },
    { id: "chats", href: "/", icon: "discussions" },
    { id: "bots", href: "/bots", icon: "bots" },
    { id: "cron", href: "/cron", icon: "clock" },
    { id: "settings", href: "/settings", icon: "settings" },
  ] as const;
</script>

<div class="mnav-zone" role="presentation">
  <nav class="mnav-capsule" data-active={activeIndex} aria-label={t("nav")}>
    <span class="mnav-thumb" aria-hidden="true"></span>
    {#each tabs as tab, i (tab.id)}
      {@const isActive = i === activeIndex}
      {@const hasAlert = tab.id === "overview" ? overviewAlert : tab.id === "chats" ? discussionAlert : false}
      <a
        href={tab.href}
        onclick={router.follow}
        class="mnav-tab"
        class:active={isActive}
        aria-label={t(tab.id)}
        title={t(tab.id)}
        aria-current={isActive ? "page" : undefined}
      >
        <span class="mnav-icon-wrap">
          <Icon name={tab.icon} size={19} />
          {#if hasAlert && !isActive}<span class="mnav-dot" aria-hidden="true"></span>{/if}
        </span>
      </a>
    {/each}
  </nav>
</div>

<style>
  .mnav-zone {
    position: fixed;
    inset: auto 0 0;
    z-index: 30;
    display: flex;
    justify-content: center;
    padding: 26px 16px var(--mnav-bottom);
    background: var(--mnav-fade);
    pointer-events: none;
  }
  .mnav-capsule {
    position: relative;
    box-sizing: border-box;
    width: var(--mnav-width);
    height: var(--mnav-height);
    padding: var(--mnav-pad);
    border: 1px solid var(--mnav-border);
    border-radius: 999px;
    background: var(--mnav-bg);
    box-shadow: var(--mnav-shadow);
    display: grid;
    grid-template-columns: repeat(5, var(--mnav-tab-w));
    grid-auto-rows: var(--mnav-tab-h);
    align-items: center;
    gap: var(--mnav-gap);
    pointer-events: auto;
  }
  .mnav-thumb {
    position: absolute;
    top: var(--mnav-pad);
    left: var(--mnav-pad);
    width: var(--mnav-tab-w);
    height: var(--mnav-tab-h);
    border-radius: 999px;
    background: var(--mnav-thumb-bg);
    transition: transform var(--mnav-dur) cubic-bezier(0.22, 1, 0.36, 1);
    pointer-events: none;
  }
  .mnav-capsule[data-active="0"] .mnav-thumb { transform: translateX(0); }
  .mnav-capsule[data-active="1"] .mnav-thumb { transform: translateX(calc(var(--mnav-step) * 1)); }
  .mnav-capsule[data-active="2"] .mnav-thumb { transform: translateX(calc(var(--mnav-step) * 2)); }
  .mnav-capsule[data-active="3"] .mnav-thumb { transform: translateX(calc(var(--mnav-step) * 3)); }
  .mnav-capsule[data-active="4"] .mnav-thumb { transform: translateX(calc(var(--mnav-step) * 4)); }
  .mnav-tab {
    position: relative;
    z-index: 1;
    width: var(--mnav-tab-w);
    height: var(--mnav-tab-h);
    border-radius: 999px;
    color: var(--text-2);
    display: flex;
    align-items: center;
    justify-content: center;
    text-decoration: none;
    cursor: pointer;
    transition: color var(--dur-fast) ease;
    -webkit-tap-highlight-color: transparent;
  }
  .mnav-tab:hover {
    color: var(--text-1);
  }
  .mnav-tab.active {
    color: var(--mnav-active-ink);
  }
  .mnav-tab:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
  .mnav-icon-wrap {
    position: relative;
    display: inline-flex;
    align-items: center;
    justify-content: center;
  }
  .mnav-icon-wrap :global(svg) {
    stroke-width: 1.65px;
  }
  .mnav-dot {
    position: absolute;
    top: -2px;
    right: -3px;
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: var(--accent-warn);
    box-shadow: 0 0 0 1.5px var(--mnav-bg);
  }
  @media (min-width: 800px) {
    .mnav-zone {
      display: none;
    }
  }
</style>
