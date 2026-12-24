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
  import PixelIcon from "../ui/PixelIcon.svelte";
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
  // The tab bar only floats on the root screens.
  const root = $derived(tabs.some((tab) => tab.href === router.path));
  const waiting = $derived(pendingRequests());
  const pending = $derived(waiting.length);
  /** The request of the toast; none once they were all put away. */
  const asked = $derived(pick(waiting.filter((p) => !ui.permissionsAway.includes(keyOf(p)))));
  // Put away, they leave a pill; the conversation's own island has its amber "OK" key.
  const requests = $derived(pending > 0 && !asked && found?.route.component !== Chat);
  let pillHeight = $state(0);
  $effect(() => {
    ui.islandExtra = (asked || requests) && pillHeight ? pillHeight + 8 : 0;
  });

  // On a phone, the tint of the bar slides under the current tab.
  const glide = (list: HTMLUListElement) => {
    const tab = found?.route.tab;
    const place = () => {
      const link = tab && list.querySelector<HTMLElement>('a[aria-current="true"]');
      // Hidden, the bar keeps the last place.
      if (!link || !link.offsetWidth) return;
      list.style.setProperty("--glide-x", `${link.offsetLeft}px`);
      list.style.setProperty("--glide-w", `${link.offsetWidth}px`);
    };
    place();
    if (typeof ResizeObserver !== "function") return;
    const seen = new ResizeObserver(place);
    seen.observe(list);
    for (const link of list.querySelectorAll("a")) seen.observe(link);
    return () => seen.disconnect();
  };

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
          <PixelIcon name="sidebar" />
        </Button>
      </div>
      <div class="new">
        <Button variant="primary" href="/new" onclick={router.follow} title={t("new_chat")} aria-label={t("new_chat")}>
          <PixelIcon name="plus" /><span class="new-label">{t("new_chat")}</span>
        </Button>
      </div>
      <ul {@attach glide}>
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
    </div>
    <div class="island bottom">
      <h2 class="recent-title">{t("recent")}</h2>
      <div class="recent">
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
      </div>
      <div class="tools">
        <QuotasHud place="sidebar" />
        <ProcessesButton place="sidebar" />
        <UpdateButton place="sidebar" />
      </div>
    </div>
  </nav>

  <!-- The content scrolls under the island: with the toast or the pill, it starts lower. -->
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
    gap: var(--shell-gap);
  }
  /* The rail keeps the same gap to the panel as the open sidebar. */
  .collapsed nav {
    width: calc(var(--sidebar-rail) + var(--shell-gap));
    padding: 0 var(--shell-gap) 0 0;
    align-items: stretch;
  }
  /* Two floating islands, 10px apart. */
  .island {
    display: flex;
    flex-direction: column;
    min-height: 0;
    border: 1px solid var(--island-border);
    border-radius: var(--island-radius);
    background: var(--island-bg);
    box-shadow: var(--island-shadow);
  }
  .island.top {
    flex-shrink: 0;
    gap: var(--space-2);
    padding: var(--space-2);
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
    border: 1px solid var(--border);
    border-radius: var(--radius-panel);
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
    font-size: var(--text-lg);
    font-weight: 700;
  }
  .new :global(.key) {
    width: 100%;
    min-height: var(--key-height);
    border-radius: 10px;
    font-weight: 600;
  }
  /* Folded: two mini islands, the logo, the keys and the icons on one column. */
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
    min-height: var(--touch);
    padding: 0 var(--space-3);
    border: 1px solid transparent;
    border-radius: 10px;
    font-weight: 550;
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
  /* In the rail, the active square is plainly emerald. */
  .collapsed nav li a[aria-current="true"] {
    border-color: color-mix(in srgb, var(--accent) 60%, transparent);
    background: color-mix(in srgb, var(--accent) 32%, transparent);
    color: var(--accent-text);
  }
  /* No background on hover: only the ink brightens. */
  @media (hover: hover) and (pointer: fine) {
    nav li a:hover {
      color: var(--text-1);
    }
  }
  /* The active tab's tint: 12% emerald at night, 10% by day. */
  nav {
    --tab-on: color-mix(in srgb, var(--accent) 12%, transparent);
  }
  :global(:root[data-theme="daylight"]) nav {
    --tab-on: color-mix(in srgb, var(--accent) 10%, transparent);
  }
  nav li a[aria-current="true"] {
    border-color: var(--accent-border);
    background: var(--tab-on);
    box-shadow: var(--tab-bevel);
    color: var(--accent-text);
  }
  /* Same 16×16 pixel icons as the mobile dock. */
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
    font-size: var(--text-ui);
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
    min-height: 40px;
    padding: 6px var(--space-2);
    border: 1px solid transparent;
    border-radius: 10px;
    font-size: var(--text-sm);
    transition: background-color var(--dur-fast) ease;
  }
  @media (hover: hover) and (pointer: fine) {
    .recent a:hover {
      color: var(--text-1);
    }
  }
  /* The list scrolls and clips: the focus ring is drawn inside the row. */
  .recent a:focus-visible {
    outline-offset: -2px;
  }
  .recent a[aria-current="true"] {
    border-color: var(--border);
    background: var(--island-raised);
    color: var(--text-1);
  }
  /* Rail 56px − 2×1 border − 2×6 island padding = 42px for the list;
     − 2×3 list padding = 36px: the square, its border and its inset bevel
     fit with 3px to spare on every side, even when scrolled to an end. */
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
  .collapsed .recent a[aria-current="true"] {
    border-color: color-mix(in srgb, var(--accent) 60%, transparent);
    background: color-mix(in srgb, var(--accent) 32%, transparent);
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
    border-radius: 7px;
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
    box-shadow: 0 0 0 1.5px var(--island-bg);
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
    border-radius: 9px;
    font-size: var(--text-xs);
  }
  /* The toast (on the right) or the amber pill (in the column of the pages),
     floating just under the island. */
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
    .toast {
      max-width: none;
    }
    /* Room for the floating bar at the end of the scroll. */
    .dock main {
      --scroll-end: var(--dock-clearance);
    }
    .full nav,
    .shell:not(.dock) nav {
      display: none;
    }
    .island {
      display: contents;
    }
    .island.bottom,
    .head,
    .new {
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
      position: relative;
      display: flex;
      flex-direction: row;
      gap: var(--dock-pad);
      padding: var(--dock-pad);
      border: 1px solid var(--border);
      border-radius: var(--radius-lg);
      background: var(--dock-bg);
      box-shadow: var(--float-shadow);
      pointer-events: auto;
    }
    /* Only the current tab shows its name: it takes the room it needs, the
       others share the rest. */
    li {
      flex: 1 1 0;
      min-width: 0;
    }
    li:has(a[aria-current="true"]) {
      flex: 0 0 auto;
    }
    ul::before {
      content: "";
      position: absolute;
      top: var(--dock-pad);
      bottom: var(--dock-pad);
      left: 0;
      width: var(--glide-w, 0);
      transform: translateX(var(--glide-x, 0));
      border: 1px solid var(--accent-border);
      border-radius: var(--radius-tab);
      background: var(--accent-soft);
      box-shadow: var(--tab-bevel);
      transition:
        transform var(--dur-panel) ease-out,
        width var(--dur-panel) ease-out;
    }
    nav li a,
    .collapsed nav li a {
      position: relative;
      justify-content: center;
      gap: var(--space-2);
      width: auto;
      height: auto;
      min-height: var(--dock-tab);
      margin: 0;
      padding: 0;
      border: 1px solid transparent;
      border-radius: var(--radius-tab);
      color: var(--text-2);
      font-size: 13px;
      font-weight: 500;
      line-height: 1.15;
      white-space: nowrap;
      transform: translateY(0);
      transition:
        background-color var(--dur-fast) ease,
        color var(--dur-fast) ease,
        transform var(--dur-press) ease-out;
    }
    @media (hover: hover) and (pointer: fine) {
      nav li a:hover {
        background: none;
        color: var(--text-1);
      }
    }
    nav li a:active {
      transform: translateY(var(--press-depth));
    }
    nav li a .label {
      display: none;
    }
    nav li a[aria-current="true"],
    .collapsed nav li a[aria-current="true"] {
      padding: 0 14px;
      border-color: transparent;
      background: none;
      box-shadow: none;
      color: var(--accent-text);
      font-weight: 600;
    }
    nav li a[aria-current="true"] .label,
    .collapsed nav li a[aria-current="true"] .label {
      display: inline;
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
