<script lang="ts">
  import PermissionsModal from "../../routes/permissions/PermissionsModal.svelte";
  import Avatar from "../avatar/Avatar.svelte";
  import { isOne } from "../i18n";
  import { router } from "../router/router.svelte";
  import { bots, chats, client, conversations, session, ui } from "../stores";
  import EmptyState from "../ui/EmptyState.svelte";
  import Icon from "../ui/Icon.svelte";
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

<div class="shell" class:full={found?.route.full}>
  <nav aria-label={t("nav")}>
    <div class="brand"><img src="/icons/icon.svg" alt="" width="22" height="22" />veloce</div>
    <ul>
      {#each tabs as tab (tab.id)}
        <li>
          <a href={tab.href} onclick={router.follow} aria-current={found?.route.tab === tab.id}>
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
    <ProcessesButton place="sidebar" />
    <UpdateButton place="sidebar" />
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
  /* One layout: a sidebar when wide, a tab bar when narrow. */
  .shell {
    display: flex;
    height: 100dvh;
    background: var(--v-bg-glow);
    padding-left: env(safe-area-inset-left);
    padding-right: env(safe-area-inset-right);
  }
  nav {
    display: flex;
    flex-direction: column;
    flex-shrink: 0;
    width: var(--v-sidebar);
    padding: var(--v-space-4) var(--v-space-3);
    gap: var(--v-space-4);
    border-right: 1px solid var(--v-border);
    background: var(--v-bar);
  }
  main {
    display: flex;
    flex: 1;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
  }
  .brand {
    display: flex;
    align-items: center;
    gap: var(--v-space-2);
    padding: 0 var(--v-space-2);
    font-size: var(--v-text-lg);
    font-weight: 700;
  }
  ul {
    display: flex;
    flex-direction: column;
    gap: var(--v-space-1);
    margin: 0;
    padding: 0;
    list-style: none;
  }
  a {
    color: var(--v-muted);
    text-decoration: none;
  }
  nav li a,
  .recent a {
    display: flex;
    align-items: center;
    gap: var(--v-space-2);
    min-height: var(--v-touch);
    padding: 0 var(--v-space-3);
    border-radius: var(--v-radius-sm);
    font-weight: 550;
  }
  nav a[aria-current="true"] {
    background: var(--v-surface-2);
    color: var(--v-ink);
  }
  .recent {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
  }
  .recent h2 {
    padding: 0 var(--v-space-3) var(--v-space-2);
    color: var(--v-subtle);
    font-size: var(--v-text-xs);
    text-transform: uppercase;
  }
  .recent span {
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .banner {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: var(--v-space-2);
    min-height: 36px;
    margin: 0;
    padding: env(safe-area-inset-top) var(--v-space-4) 0;
    border: 0;
    background: var(--v-surface-2);
    color: var(--v-muted);
    font-size: var(--v-text-sm);
  }
  .requests {
    min-height: var(--v-touch);
    background: var(--v-accent-soft);
    color: var(--v-accent);
    font-weight: 600;
    cursor: pointer;
  }

  @media (max-width: 799px) {
    .shell {
      flex-direction: column;
    }
    main {
      order: 0;
    }
    nav {
      order: 1;
      width: auto;
      padding: var(--v-space-1) var(--v-space-2) max(var(--v-space-1), env(safe-area-inset-bottom));
      border-right: 0;
      border-top: 1px solid var(--v-border);
    }
    .brand,
    .recent {
      display: none;
    }
    ul {
      flex-direction: row;
    }
    li {
      flex: 1;
    }
    nav li a {
      flex-direction: column;
      justify-content: center;
      gap: 2px;
      min-height: 50px;
      font-size: var(--v-text-xs);
    }
    nav li a[aria-current="true"] {
      background: var(--v-accent-soft);
      color: var(--v-accent);
    }
    .full nav {
      display: none;
    }
    .full main {
      padding-bottom: env(safe-area-inset-bottom);
    }
  }
</style>
