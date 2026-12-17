<script lang="ts">
  import PermissionsModal from "../../routes/permissions/PermissionsModal.svelte";
  import Avatar from "../avatar/Avatar.svelte";
  import { isOne } from "../i18n";
  import { router } from "../router/router.svelte";
  import { bots, chats, client, conversations, prefs, session, ui } from "../stores";
  import EmptyState from "../ui/EmptyState.svelte";
  import Icon from "../ui/Icon.svelte";
  import Logo from "../ui/Logo.svelte";
  import { toasts } from "../ui/toast.svelte";
  import { t } from "./messages";
  import { resolve } from "./routes";
  import ProcessesButton from "./ProcessesButton.svelte";
  import UpdateButton from "./UpdateButton.svelte";

  const found = $derived(resolve(router.path));
  const tabs = [
    { id: "chats", href: "/", icon: "chat" },
    { id: "bots", href: "/bots", icon: "bot" },
    { id: "settings", href: "/settings", icon: "settings" },
  ] as const;
  // The tab bar only floats on the three root screens.
  const root = $derived(tabs.some((tab) => tab.href === router.path));
  const pending = $derived(chats.pending.length);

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
      <button
        type="button"
        class="fold"
        aria-label={prefs.sidebarCollapsed ? t("sidebar_show") : t("sidebar_hide")}
        aria-expanded={!prefs.sidebarCollapsed}
        onclick={() => (prefs.sidebarCollapsed = !prefs.sidebarCollapsed)}
      >
        <Icon name="sidebar" size={16} />
      </button>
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
            <Icon name={tab.icon} />
            <span>{t(tab.id)}</span>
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

  <main>
    {#if session.status !== "open"}
      <p class="banner" role="status">{t("reconnecting")}</p>
    {/if}
    {#if pending > 0}
      <button type="button" class="banner requests" onclick={() => (ui.permissionsOpen = true)}>
        <Icon name="bell" />
        {t(isOne(pending) ? "requests_one" : "requests_other", { n: pending })}
      </button>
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
  .fold {
    display: grid;
    place-items: center;
    width: var(--touch);
    height: var(--touch);
    border: 0;
    border-radius: var(--radius-sm);
    background: transparent;
    color: var(--text-2);
    cursor: pointer;
    transition: background-color var(--dur-fast) ease;
  }
  .fold:hover {
    background: var(--surface-2);
    color: var(--text-1);
  }
  /* Folded: a rail with the logo, the toggle and the three icons. */
  .collapsed .head {
    flex-direction: column;
    justify-content: center;
    gap: var(--space-1);
    padding-top: var(--space-2);
  }
  .collapsed .brand span,
  .collapsed nav li span,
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
  .banner {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: var(--space-2);
    min-height: var(--banner-height);
    margin: 0;
    padding: env(safe-area-inset-top) var(--space-4) 0;
    border: 0;
    border-bottom: 1px solid var(--border);
    background: var(--surface-2);
    color: var(--text-2);
    font-size: var(--text-sm);
  }
  /* Amber: a permission request is waiting. */
  .requests {
    min-height: var(--touch);
    background: var(--accent-warn-soft);
    color: var(--accent-warn);
    font-weight: 600;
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
      padding: var(--space-6) calc(var(--dock-side) + env(safe-area-inset-right)) calc(var(--dock-bottom) + env(safe-area-inset-bottom)) calc(var(--dock-side) + env(safe-area-inset-left));
      /* The fade lets the content go under the bar. */
      background: var(--fade-bottom);
      pointer-events: none;
    }
    ul {
      flex-direction: row;
      padding: var(--space-1);
      border: 1px solid var(--border);
      border-radius: var(--radius-lg);
      background: var(--surface-2);
      box-shadow: var(--float-shadow);
      pointer-events: auto;
    }
    li {
      flex: 1;
    }
    nav li a,
    .collapsed nav li a {
      flex-direction: column;
      justify-content: center;
      gap: var(--space-hair);
      width: auto;
      min-height: calc(var(--dock-height) - 2 * var(--space-1));
      padding: 0;
      font-size: var(--text-xs);
    }
    .collapsed nav li span {
      display: inline;
    }
    nav li a[aria-current="true"] {
      background: var(--accent-soft);
      color: var(--accent-text);
    }
  }
</style>
