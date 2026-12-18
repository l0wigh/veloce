<script lang="ts">
  import Chat from "../../routes/chat/Chat.svelte";
  import PermissionsModal from "../../routes/permissions/PermissionsModal.svelte";
  import Avatar from "../avatar/Avatar.svelte";
  import { isOne } from "../i18n";
  import { router } from "../router/router.svelte";
  import { bots, chats, client, conversations, prefs, session, ui } from "../stores";
  import Button from "../ui/Button.svelte";
  import EmptyState from "../ui/EmptyState.svelte";
  import Icon from "../ui/Icon.svelte";
  import PixelIcon from "../ui/PixelIcon.svelte";
  import Logo from "../ui/Logo.svelte";
  import { toasts } from "../ui/toast.svelte";
  import { t } from "./messages";
  import { resolve } from "./routes";
  import ProcessesButton from "./ProcessesButton.svelte";
  import UpdateButton from "./UpdateButton.svelte";

  const found = $derived(resolve(router.path));
  const tabs = [
    { id: "chats", href: "/", pixel: "discussions" },
    { id: "bots", href: "/bots", pixel: "bots" },
    { id: "settings", href: "/settings", pixel: "settings" },
  ] as const;
  // The tab bar only floats on the three root screens.
  const root = $derived(tabs.some((tab) => tab.href === router.path));
  const pending = $derived(chats.pending.length);
  // The conversation's own island already has its amber "OK" key.
  const requests = $derived(pending > 0 && found?.route.component !== Chat);
  let pillHeight = $state(0);

  // A server without any bot yet: the first-run assistant, once.
  let welcomed = false;
  $effect(() => {
    if (welcomed || !bots.loaded || !session.can("bot.create")) return;
    welcomed = true;
    if (bots.names.length === 0 && router.path === "/") {
      router.navigate("/setup", { replace: true });
    }
  });

  // Already paired: the pairing link has nothing left to do.
  $effect(() => {
    if (router.path === "/pair") router.navigate("/", { replace: true });
  });

  $effect(() =>
    client.onNotification((n) => {
      if (n.method === "device_paired") {
        toasts.show(t("paired", { name: n.params.device.name }), "ok");
      }
    }),
  );
</script>

<div class="shell" class:collapsed={prefs.sidebarCollapsed} class:dock={root} class:full={found?.route.full}>
  <nav aria-label={t("nav")}>
    <div class="head">
      <div class="brand"><Logo size={22} /><span>veloce</span></div>
      <Button icon title={prefs.sidebarCollapsed ? t("sidebar_show") : t("sidebar_hide")}
        aria-label={prefs.sidebarCollapsed ? t("sidebar_show") : t("sidebar_hide")}
        aria-expanded={!prefs.sidebarCollapsed}
        onclick={() => (prefs.sidebarCollapsed = !prefs.sidebarCollapsed)}
      >
        <PixelIcon name="sidebar" />
      </Button>
    </div>
    <ul>
      {#each tabs as tab (tab.id)}
        <li>
          <a
            href={tab.href}
            onclick={router.follow}
            aria-current={found?.route.tab === tab.id}
            aria-label={t(tab.id)}
          >
            <span class="pix">
              <PixelIcon name={tab.pixel} />
              {#if tab.id === "chats" && pending > 0}<i class="dot" aria-hidden="true"></i>{/if}
            </span>
            <span class="label">{t(tab.id)}</span>
          </a>
        </li>
      {/each}
    </ul>
    <div class="recent">
      <h2>{t("recent")}</h2>
      {#each conversations.list.slice(0, 15) as c (c.id)}
        {@const state = conversations.state(c.id)}
        <a href="/c/{c.id}" onclick={router.follow} aria-current={router.path === `/c/${c.id}`}>
          <Avatar
            bot={c.bot}
            size={22}
            state={state === "permission" ? "permission" : state === "running" ? "stream" : "idle"}
          />
          <span>{c.title || t("untitled")}</span>
        </a>
      {/each}
    </div>
    <div class="tools">
      <ProcessesButton place="sidebar" />
      <UpdateButton place="sidebar" />
    </div>
  </nav>

  <!-- The content scrolls under the island: with the pill, it starts lower. -->
  <main style:--island-extra={requests && pillHeight ? `${pillHeight + 8}px` : null}>
    {#if requests}
      <div class="requests">
        <button type="button" bind:offsetHeight={pillHeight} onclick={() => (ui.permissionsOpen = true)}>
          <Icon name="bell" />
          {t(isOne(pending) ? "requests_one" : "requests_other", { n: pending })}
        </button>
      </div>
    {/if}
    {#if found}
      {@const Screen = found.route.component}
      <!-- A new screen for each address: no state leaks from one to the other. -->
      {#key router.path}
        <Screen params={found.params} />
      {/key}
    {:else}
      <EmptyState title={t("not_found")}>
        <a href="/" onclick={router.follow}>{t("home")}</a>
      </EmptyState>
    {/if}
  </main>
</div>

<PermissionsModal />

<style>
  /* Wide: the shell (--shell-bg) holds the sidebar and wraps the panel by --shell-gap.
     Narrow: the panel takes the screen and the tab bar floats above it. */
  .shell {
    display: flex;
    height: 100dvh;
    padding: var(--shell-gap) var(--shell-gap) var(--shell-gap) 0;
    background: var(--shell-bg);
    color: var(--text-1);
  }
  .shell.collapsed {
    padding-left: var(--shell-gap);
  }
  nav {
    display: flex;
    flex-direction: column;
    flex-shrink: 0;
    width: var(--sidebar-width);
    min-height: 0;
    padding: 0 var(--shell-gap);
    gap: var(--space-3);
  }
  .collapsed nav {
    width: var(--sidebar-rail);
    padding: 0;
    align-items: center;
  }
  main {
    position: relative;
    display: flex;
    flex: 1;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
    overflow: hidden;
    border: 1px solid var(--border);
    border-radius: var(--radius-panel);
    background: var(--panel-bg);
  }
  .head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    min-height: var(--sidebar-head);
    padding: 0 var(--space-1);
  }
  .brand {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    font-size: var(--text-lg);
    font-weight: 700;
  }
  /* Folded: a rail with the logo, the toggle and the three icons. */
  .collapsed .head {
    flex-direction: column;
    justify-content: center;
    gap: var(--space-1);
    padding-top: var(--space-2);
  }
  .collapsed .brand span,
  .collapsed nav li .label,
  .collapsed .recent,
  .collapsed .tools {
    display: none;
  }
  ul {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    margin: 0;
    padding: 0;
    list-style: none;
  }
  a {
    color: var(--text-2);
    text-decoration: none;
  }
  nav li a,
  .recent a {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    min-height: var(--touch);
    padding: 0 var(--space-3);
    border-radius: var(--radius-sm);
    font-weight: 550;
    transition: background-color var(--dur-fast) ease;
  }
  .collapsed nav li a {
    justify-content: center;
    width: var(--touch);
    padding: 0;
  }
  nav a:hover {
    background: var(--surface-1);
    color: var(--text-1);
  }
  nav a[aria-current="true"] {
    background: var(--surface-2);
    color: var(--text-1);
  }
  /* Same 16×16 pixel icons as the mobile dock; the dot only shows there. */
  .pix {
    position: relative;
    display: inline-flex;
    flex-shrink: 0;
  }
  .dot {
    display: none;
  }
  .recent {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
  }
  .recent h2 {
    padding: 0 var(--space-3) var(--space-2);
    color: var(--text-3);
    font-size: var(--text-xs);
    text-transform: uppercase;
  }
  .recent span {
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .tools {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }
  /* Amber pill floating just under the island, in the column of the pages. */
  .requests {
    position: absolute;
    z-index: var(--z-island);
    top: calc(var(--island-top) + var(--island-height) + 8px);
    left: 0;
    right: 0;
    padding: var(--page-pad);
    padding-block: 0;
    pointer-events: none;
  }
  .requests button {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: var(--space-2);
    width: 100%;
    max-width: var(--column-width);
    min-height: var(--touch);
    margin: 0 auto;
    padding: var(--space-2) var(--space-4);
    border: 1px solid color-mix(in srgb, var(--accent-warn) 35%, transparent);
    border-radius: 12px;
    /* The island's surface, tinted amber. */
    background:
      linear-gradient(var(--accent-warn-soft), var(--accent-warn-soft)),
      var(--island-bg);
    box-shadow: var(--island-shadow);
    color: var(--accent-warn);
    font-size: var(--text-sm);
    font-weight: 600;
    pointer-events: auto;
    cursor: pointer;
  }

  @media (max-width: 799px) {
    .shell,
    .shell.collapsed {
      display: block;
      padding: 0;
      background: var(--panel-bg);
    }
    main {
      height: 100%;
      border: 0;
      border-radius: 0;
    }
    .requests {
      padding: 0 var(--island-side);
    }
    /* Room for the floating bar at the end of the scroll. */
    .dock main {
      --scroll-end: var(--dock-clearance);
    }
    .full nav,
    .shell:not(.dock) nav {
      display: none;
    }
    .head,
    .recent,
    .tools {
      display: none;
    }
    nav,
    .collapsed nav {
      position: fixed;
      z-index: 5;
      left: 0;
      right: 0;
      bottom: 0;
      width: auto;
      align-items: stretch;
      padding: 20px calc(var(--dock-side) + env(safe-area-inset-right)) calc(var(--dock-bottom) + env(safe-area-inset-bottom)) calc(var(--dock-side) + env(safe-area-inset-left));
      /* The fade lets the content go under the bar. */
      background: var(--fade-bottom);
      pointer-events: none;
    }
    ul {
      display: grid;
      grid-template-columns: repeat(3, 1fr);
      gap: var(--dock-pad);
      padding: var(--dock-pad);
      border: 1px solid var(--border);
      border-radius: var(--radius-lg);
      background: var(--dock-bg);
      box-shadow: var(--float-shadow);
      pointer-events: auto;
    }
    nav li a,
    .collapsed nav li a {
      position: relative;
      flex-direction: column;
      justify-content: center;
      gap: 4px;
      width: auto;
      min-height: var(--dock-tab);
      padding: 6px 4px 7px;
      border: 1px solid transparent;
      border-radius: var(--radius-tab);
      color: var(--text-2);
      font-size: 11px;
      font-weight: 500;
      line-height: 1.15;
      transform: translateY(0);
      transition:
        background-color var(--dur-fast) ease,
        color var(--dur-fast) ease,
        transform var(--dur-press) ease-out;
    }
    nav li a:hover {
      background: none;
      color: var(--text-1);
    }
    nav li a:active {
      transform: translateY(var(--press-depth));
    }
    .collapsed nav li .label {
      display: inline;
    }
    nav li a[aria-current="true"] {
      border-color: var(--accent-border);
      background: var(--accent-soft);
      box-shadow: var(--tab-bevel);
      color: var(--accent-text);
      font-weight: 600;
    }
    nav li a[aria-current="true"]::after {
      content: "";
      position: absolute;
      bottom: 3px;
      left: 50%;
      width: 14px;
      height: 2px;
      border-radius: 2px;
      background: var(--accent);
      transform: translateX(-50%);
    }
    .dot {
      display: block;
      position: absolute;
      top: -2px;
      right: -4px;
      width: 6px;
      height: 6px;
      border-radius: 50%;
      background: var(--accent-warn);
    }
  }
</style>
