<script lang="ts">
  import Chat from "../../routes/chat/Chat.svelte";
  import PermissionsModal from "../../routes/permissions/PermissionsModal.svelte";
  import PermissionToast from "../../routes/permissions/PermissionToast.svelte";
  import { keyOf, pick } from "../../routes/permissions/queue";
  import Avatar from "../avatar/Avatar.svelte";
  import { defaultLook } from "../avatar/look";
  import { isOne } from "../i18n";
  import { router } from "../router/router.svelte";
  import { bots, chats, client, conversations, pendingRequests, prefs, session, ui } from "../stores";
  import Button from "../ui/Button.svelte";
  import EmptyState from "../ui/EmptyState.svelte";
  import Icon from "../ui/Icon.svelte";
  import Logo from "../ui/Logo.svelte";
  import { toasts } from "../ui/toast.svelte";
  import { t } from "./messages";
  import { resolve } from "./routes";
  import ProcessesButton from "./ProcessesButton.svelte";
  import QuotasHud from "./QuotasHud.svelte";
  import UpdateButton from "./UpdateButton.svelte";

  const found = $derived(resolve(router.path));
  const tabs = [
    { id: "overview", href: "/overview", pixel: "overview" },
    { id: "chats", href: "/", pixel: "discussions" },
    { id: "bots", href: "/bots", pixel: "bots" },
    { id: "cron", href: "/cron", pixel: "clock" },
    { id: "settings", href: "/settings", pixel: "settings" },
  ] as const;
  // The tab bar only shows on the root screens.
  const root = $derived(tabs.some((tab) => tab.href === router.path));
  const waiting = $derived(pendingRequests());
  const pending = $derived(waiting.length);
  /** The request of the toast; none once they were all put away. */
  const asked = $derived(pick(waiting.filter((p) => !ui.permissionsAway.includes(keyOf(p)))));
  // Put away, they leave a pill; the conversation's own bar has its amber "OK" key.
  const requests = $derived(pending > 0 && !asked && found?.route.component !== Chat);
  let pillHeight = $state(0);
  $effect(() => {
    ui.islandExtra = (asked || requests) && pillHeight ? pillHeight + 8 : 0;
  });

  const drawer = (dialog: HTMLDialogElement) => {
    dialog.showModal();
    return () => dialog.close();
  };
  // Gone with a change of screen, or when the window becomes wide.
  $effect(() => {
    void router.path;
    ui.drawerOpen = false;
  });
  $effect(() => {
    const wide = matchMedia("(min-width: 800px)");
    const close = () => (ui.drawerOpen = false);
    wide.addEventListener("change", close);
    return () => wide.removeEventListener("change", close);
  });

  // A server without any bot yet: the first-run assistant, once.
  let welcomed = false;
  $effect(() => {
    if (welcomed || !bots.loaded || !session.can("bot.create")) return;
    welcomed = true;
    if (bots.names.length === 0 && Object.keys(bots.broken).length === 0 && router.path === "/") {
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

{#snippet recents()}
  {#each conversations.list.slice(0, 15) as c (c.id)}
    {@const state = conversations.state(c.id)}
    {@const title = c.title || t("untitled")}
    <a
      href="/c/{c.id}"
      onclick={router.follow}
      aria-current={router.path === `/c/${c.id}`}
      title={bots.roles[c.bot] ? `${title} — ${c.bot}, ${bots.roles[c.bot]}` : `${title} — ${c.bot}`}
      aria-label={title}
    >
      <span class="lcd" style:--tint={(bots.looks[c.bot] ?? defaultLook(c.bot)).body}>
        <Avatar
          bot={c.bot}
          size={24}
          state={state === "permission" ? "permission" : state === "running" ? "stream" : "idle"}
        />
      </span>
      <span class="title">{title}</span>
      {#if state === "permission"}
        <i class="mark warn" aria-hidden="true"></i>
      {:else if state === "running"}
        <i class="mark work" aria-hidden="true"></i>
      {/if}
    </a>
  {/each}
{/snippet}

<div class="shell" class:collapsed={prefs.sidebarCollapsed} class:dock={root} class:full={found?.route.full}>
  <nav aria-label={t("nav")}>
    <div class="island top">
      <div class="head">
        <div class="brand"><Logo size={22} /><span>veloce</span></div>
        <Button square small title={prefs.sidebarCollapsed ? t("sidebar_show") : t("sidebar_hide")}
          aria-label={prefs.sidebarCollapsed ? t("sidebar_show") : t("sidebar_hide")}
          aria-expanded={!prefs.sidebarCollapsed}
          onclick={() => (prefs.sidebarCollapsed = !prefs.sidebarCollapsed)}
        >
          <Icon name="sidebar" />
        </Button>
      </div>
      <div class="new">
        <Button variant="primary" href="/new" onclick={router.follow} title={t("new_chat")} aria-label={t("new_chat")}>
          <Icon name="plus" /><span class="new-label">{t("new_chat")}</span>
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
                <Icon name={tab.pixel} />
                {#if tab.id === "chats" && pending > 0}<i class="dot" aria-hidden="true"></i>{/if}
              </span>
              <span class="label" class:wide={tab.id === "cron"}>{t(tab.id)}</span>
              {#if tab.id === "cron"}<span class="label short">{t("cron_short")}</span>{/if}
            </a>
          </li>
        {/each}
      </ul>
    </div>
    <div class="island bottom">
      <h2 class="recent-title">{t("recent")}</h2>
      <div class="recent">
        {@render recents()}
      </div>
      <div class="tools">
        <QuotasHud place="sidebar" />
        <ProcessesButton place="sidebar" />
        <UpdateButton place="sidebar" />
      </div>
    </div>
  </nav>

  <!-- With the toast or the pill, it starts lower. -->
  <main style:--island-extra={ui.islandExtra ? `${ui.islandExtra}px` : null}>
    {#if asked}
      {@const request = asked}
      <div class="requests">
        <div class="toast" bind:offsetHeight={pillHeight}>
          <PermissionToast
            {request}
            more={pending - 1}
            onlook={() => ui.review(keyOf(request))}
            onclose={() => (ui.permissionsAway = waiting.map(keyOf))}
          />
        </div>
      </div>
    {:else if requests}
      <div class="requests">
        <button type="button" bind:offsetHeight={pillHeight} onclick={() => ui.review()}>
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

{#if ui.drawerOpen}
  <dialog
    class="drawer"
    aria-label={t("nav")}
    {@attach drawer}
    oncancel={(e) => {
      e.preventDefault();
      ui.drawerOpen = false;
    }}
    onclick={(e) => e.target === e.currentTarget && (ui.drawerOpen = false)}
  >
    <div class="drawer-body">
      <div class="head">
        <div class="brand"><Logo size={22} /><span>veloce</span></div>
        <Button icon aria-label={t("menu_close")} title={t("menu_close")} onclick={() => (ui.drawerOpen = false)}>
          <Icon name="close" />
        </Button>
      </div>
      <Button variant="primary" block href="/new" onclick={router.follow}><Icon name="plus" />{t("new_chat")}</Button>
      <h2 class="recent-title">{t("recent")}</h2>
      <div class="recent">{@render recents()}</div>
      <div class="tools">
        <QuotasHud place="drawer" />
        <ProcessesButton place="drawer" />
        <UpdateButton place="drawer" />
      </div>
    </div>
  </dialog>
{/if}

<PermissionsModal />

<style>
  /* Wide: the sidebar and the panel, side by side, split by a filet.
     Narrow: the panel takes the screen, the tab bar sits below it. */
  .shell {
    display: flex;
    height: 100dvh;
    background: var(--shell-bg);
    color: var(--text-1);
  }
  nav {
    display: flex;
    flex-direction: column;
    flex-shrink: 0;
    width: var(--sidebar-width);
    min-height: 0;
    border-right: 1px solid var(--border);
    background: var(--surface);
  }
  .collapsed nav {
    width: var(--sidebar-rail);
    align-items: stretch;
  }
  .island {
    display: flex;
    flex-direction: column;
    min-height: 0;
  }
  .island.top {
    flex-shrink: 0;
    gap: 10px;
    padding: 10px var(--space-2);
  }
  .island.bottom {
    flex: 1;
    padding: var(--space-2) var(--space-2) var(--space-2);
  }
  main {
    --island-clear: calc(var(--island-rest) + var(--island-extra, 0px));
    position: relative;
    display: flex;
    flex: 1;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
    overflow: hidden;
    background: var(--panel-bg);
  }
  .head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    min-height: var(--touch-sm);
    padding: 0 0 0 var(--space-2);
  }
  .brand {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    font-size: var(--text-md);
    font-weight: 600;
  }
  .new :global(.key) {
    width: 100%;
    min-height: var(--key-height);
  }
  /* Folded: the logo, the keys and the icons on one column. */
  .collapsed .island.top {
    align-items: center;
    padding: var(--space-2) 6px;
  }
  .collapsed .head {
    flex-direction: column;
    justify-content: center;
    gap: var(--space-2);
    padding: 0;
  }
  .collapsed .new :global(.key) {
    width: var(--key-height);
    padding: 0;
  }
  .collapsed .brand span,
  .collapsed .new-label,
  .collapsed nav li .label,
  .collapsed .recent-title,
  .collapsed .title,
  .collapsed .tools {
    display: none;
  }
  ul {
    display: flex;
    flex-direction: column;
    gap: var(--space-hair);
    margin: 0;
    padding: 0;
    list-style: none;
  }
  a {
    color: var(--text-2);
    text-decoration: none;
  }
  nav li a {
    position: relative;
    display: flex;
    align-items: center;
    gap: var(--space-2);
    min-height: 32px;
    padding: 0 9px;
    border-radius: var(--radius-sm);
    font-size: var(--text-sm);
    font-weight: 500;
    transition: background-color var(--dur-fast) ease;
  }
  .collapsed nav li a {
    justify-content: center;
    width: 36px;
    min-height: 36px;
    height: 36px;
    margin: 0 auto;
    padding: 0;
  }
  @media (hover: hover) and (pointer: fine) {
    nav li a:hover {
      background: var(--surface-hover);
      color: var(--text-1);
    }
  }
  nav li a[aria-current="true"] {
    background: var(--accent-soft);
    color: var(--accent-text);
  }
  .pix {
    position: relative;
    display: inline-flex;
    flex-shrink: 0;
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
  .recent-title {
    margin: 0;
    padding: var(--space-1) var(--space-2) var(--space-2);
    color: var(--text-2);
    font-size: var(--text-2xs);
    font-weight: 600;
  }
  .recent {
    display: flex;
    flex: 1;
    flex-direction: column;
    gap: var(--space-hair);
    min-height: 0;
    overflow-y: auto;
  }
  .recent a {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    min-height: 34px;
    padding: 2px var(--space-2);
    border-radius: var(--radius-sm);
    font-size: var(--text-key);
    transition: background-color var(--dur-fast) ease;
  }
  @media (hover: hover) and (pointer: fine) {
    .recent a:hover {
      background: var(--surface-hover);
      color: var(--text-1);
    }
  }
  /* The list scrolls and clips: the focus ring is drawn inside the row. */
  .recent a:focus-visible {
    outline-offset: -2px;
  }
  .recent a[aria-current="true"] {
    background: var(--surface-hover);
    color: var(--text-1);
  }
  .collapsed .island.bottom {
    padding: var(--space-2) 6px;
  }
  .collapsed .recent {
    align-items: center;
    padding: 3px;
  }
  .collapsed .recent a {
    position: relative;
    justify-content: center;
    width: 36px;
    min-height: 36px;
    height: 36px;
    flex-shrink: 0;
    padding: 0;
  }
  /* The companion in a mini-LCD tinted with the bot's color, 3px of air around it. */
  .lcd {
    display: inline-flex;
    flex-shrink: 0;
    align-items: center;
    justify-content: center;
    width: 30px;
    height: 30px;
    overflow: hidden;
    border-radius: var(--radius-sm);
    background: color-mix(in srgb, var(--tint, transparent) var(--frame-tint), var(--surface-1));
    box-shadow: inset 0 0 0 1px var(--border);
  }
  .title {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .mark {
    flex-shrink: 0;
    width: 6px;
    height: 6px;
    margin-right: var(--space-1);
    border-radius: 50%;
  }
  .mark.warn {
    background: var(--accent-warn);
  }
  .mark.work {
    background: var(--accent);
    opacity: 0.8;
  }
  /* In the rail, the mark sits in the square's corner, inside its edges. */
  .collapsed .mark {
    position: absolute;
    top: 2px;
    right: 2px;
    margin: 0;
    box-shadow: 0 0 0 1.5px var(--surface);
  }
  .tools {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }
  .tools:not(:empty) {
    padding-top: var(--space-2);
  }
  /* Compact keys: beats the 40px of Button's .block. */
  .tools :global(.key.block) {
    min-height: var(--touch-sm);
    font-size: var(--text-xs);
  }
  /* The toast (on the right) or the amber pill (in the column of the pages),
     just under the bar. */
  .requests {
    position: absolute;
    /* Above the side view (3) when it covers the thread. */
    z-index: 4;
    top: calc(var(--island-top) + var(--island-height) + 8px);
    left: 0;
    right: 0;
    padding: var(--page-pad);
    padding-block: 0;
    pointer-events: none;
  }
  .toast {
    max-width: 420px;
    margin-left: auto;
  }
  .requests > button {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: var(--space-2);
    width: 100%;
    max-width: var(--column-width);
    min-height: var(--touch);
    margin: 0 auto;
    padding: var(--space-2) var(--space-4);
    border: 1px solid var(--warn-border);
    border-radius: var(--radius-md);
    background:
      linear-gradient(var(--accent-warn-soft), var(--accent-warn-soft)),
      var(--canvas);
    color: var(--warn-text);
    font-size: var(--text-sm);
    font-weight: 600;
    pointer-events: auto;
    cursor: pointer;
  }

  .label.short {
    display: none;
  }
  .drawer {
    width: 280px;
    max-width: calc(100% - 48px);
    height: 100dvh;
    max-height: none;
    margin: 0;
    padding: 0;
    border: 0;
    border-right: 1px solid var(--border);
    background: var(--surface);
    color: var(--text-1);
  }
  .drawer::backdrop {
    background: var(--overlay);
  }
  .drawer-body {
    display: flex;
    flex-direction: column;
    gap: 10px;
    height: 100%;
    padding: calc(10px + env(safe-area-inset-top, 0px)) var(--space-2) calc(10px + env(safe-area-inset-bottom, 0px));
  }
  .drawer .recent a {
    min-height: var(--touch);
  }

  @media (max-width: 799px) {
    .shell {
      flex-direction: column-reverse;
    }
    .requests {
      padding: 0 var(--island-side);
    }
    .toast {
      max-width: none;
    }
    .full nav,
    .shell:not(.dock) nav,
    .island.bottom,
    nav .head,
    .new {
      display: none;
    }
    nav,
    .collapsed nav {
      width: 100%;
      padding: 0 var(--space-2) env(safe-area-inset-bottom);
      border-top: 1px solid var(--border);
      border-right: 0;
      background: var(--canvas);
    }
    .island.top,
    .collapsed .island.top {
      align-items: stretch;
      padding: 0;
    }
    ul {
      flex-direction: row;
      align-items: center;
      justify-content: space-around;
      height: var(--dock-height);
    }
    nav li a,
    .collapsed nav li a {
      justify-content: center;
      width: auto;
      min-width: 44px;
      height: 44px;
      min-height: 44px;
      margin: 0;
      padding: 0 10px;
      font-size: var(--text-xs);
      white-space: nowrap;
    }
    /* Only the current tab shows its name. */
    nav li a .label {
      display: none;
    }
    nav li a[aria-current="true"] .label,
    .collapsed nav li a[aria-current="true"] .label {
      display: inline;
    }
    nav li a[aria-current="true"] .label.wide,
    .collapsed nav li a[aria-current="true"] .label.wide {
      display: none;
    }
  }
</style>
