<script lang="ts">
  // The first-run assistant: the frame around the steps.
  import { type Component, onDestroy } from "svelte";
  import { router } from "../../lib/router/router.svelte";
  import { bots, conversations, session } from "../../lib/stores";
  import { Button, confirm, Icon, Logo, Spinner } from "../../lib/ui";
  import Choose from "./Choose.svelte";
  import Connect from "./connect/Connect.svelte";
  import FirstBot from "./FirstBot.svelte";
  import { flow, reachable, STEPS, type Step } from "./flow.svelte";
  import { t } from "./messages";
  import { net } from "./net.svelte";
  import Welcome from "./Welcome.svelte";

  let { params }: { params: { step?: string } } = $props();

  const SCREENS: Record<Step, Component> = { choose: Choose, connect: Connect, bot: FirstBot };

  const step = $derived(reachable(params.step, flow.saved));
  const index = $derived(step === "welcome" ? -1 : STEPS.indexOf(step));
  const supported = $derived(
    session.can("provider.list") &&
      session.can("providers.status") &&
      session.can("provider.models") &&
      session.can("bot.create") &&
      session.can("conversation.create"),
  );

  // Given up with the back key of the browser: the next setup is a whole one.
  onDestroy(() => {
    if (flow.saved.changing && !router.path.startsWith("/setup")) flow.set({ changing: false });
  });

  // Completed in another tab: the lists do not follow by themselves.
  let asked = "";
  $effect(() => {
    const { status, bot } = flow.saved;
    if (status !== "done" || !bots.loaded || bots.names.includes(bot) || asked === bot) return;
    asked = bot;
    // The conversations first: the known bot is what sends there.
    void conversations
      .refresh()
      .then(() => bots.refresh())
      .catch(() => {});
  });

  // A link to a step that cannot be shown yet: the address follows.
  $effect(() => {
    const { status, bot, conversation, changing } = flow.saved;
    if (!router.path.startsWith("/setup")) return;
    if (bots.loaded) {
      const exists = bots.names.includes(bot);
      if (changing && !exists) return flow.set({ changing: false });
      if (changing && step === "welcome") return flow.back();
      // Already completed (back key, other tab): not a second bot by mistake.
      if (status === "done" && !changing && exists) {
        const gone = conversations.loaded && !conversations.get(conversation ?? -1);
        router.navigate(conversation === null || gone ? "/" : `/c/${conversation}`, { replace: true });
        return;
      }
    }
    const path = step === "welcome" ? "/setup" : `/setup/${step}`;
    if (router.path.startsWith("/setup") && router.path !== path) {
      router.navigate(path, { replace: true });
    }
  });

  async function quit() {
    // Back to the conversation: there is nothing to resume.
    if (flow.saved.changing) return flow.leave();
    const sure = await confirm({
      title: t("quit_title"),
      message: t("quit_message"),
      confirmLabel: t("quit_confirm"),
    });
    if (sure) flow.leave();
  }
</script>

<div class="setup">
  {#if index >= 0}
    <header>
      <span class="brand"><Logo size={22} /><span>veloce</span></span>
      <ol
        aria-label={t("progress", {
          n: index + 1,
          total: STEPS.length,
          label: t(`step_${STEPS[index]}`),
        })}
      >
        {#each STEPS as name, i (name)}
          <li class:active={i === index} class:done={i < index} aria-current={i === index ? "step" : undefined}>
            <span class="num">{#if i < index}<Icon name="check" size={13} />{:else}{i + 1}{/if}</span>
            <span class="label">{t(`step_${name}`)}</span>
          </li>
        {/each}
      </ol>
      <Button square aria-label={t("close")} title={t("close")} onclick={quit}>
        <Icon name="close" />
      </Button>
    </header>
  {/if}

  {#if net.state === "offline"}
    <div class="net offline" role="alert">
      <span>{t("offline")}</span>
      <Button small onclick={() => session.reconnect()}>{t("retry")}</Button>
    </div>
  {:else if net.state === "reconnecting"}
    <div class="net" role="status"><Spinner size={14} /><span>{t("reconnecting")}</span></div>
  {/if}

  {#if !session.info}
    <div class="wait"><Spinner size={28} /></div>
  {:else if !supported}
    <div class="wait"><p>{t("unsupported")}</p></div>
  {:else if step === "welcome"}
    <Welcome />
  {:else}
    {@const Screen = SCREENS[step]}
    <Screen />
  {/if}
</div>

<style>
  .setup {
    display: flex;
    flex: 1;
    flex-direction: column;
    min-height: 0;
    padding: env(safe-area-inset-top, 0px) env(safe-area-inset-right, 0px) 0
      env(safe-area-inset-left, 0px);
  }
  header {
    display: flex;
    flex-shrink: 0;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-3);
    min-height: 60px;
    padding: 10px 24px;
    border-bottom: var(--hairline) solid var(--border);
  }
  .brand {
    display: inline-flex;
    flex-shrink: 0;
    align-items: center;
    gap: var(--space-2);
    font-weight: 600;
  }
  ol {
    display: flex;
    align-items: center;
    gap: 10px;
    min-width: 0;
    margin: 0;
    padding: 0;
    list-style: none;
  }
  li {
    display: inline-flex;
    align-items: center;
    gap: 7px;
    color: var(--text-3);
    font-size: var(--text-key);
    font-weight: 500;
    white-space: nowrap;
  }
  li + li::before {
    content: "";
    width: 20px;
    height: 1px;
    margin-right: 3px;
    background: var(--border-strong);
  }
  .num {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 24px;
    height: 24px;
    border: var(--hairline) solid var(--border-strong);
    border-radius: 50%;
    background: var(--surface);
    color: var(--text-2);
    font-size: var(--text-xs);
    font-weight: 600;
  }
  .active {
    color: var(--text-1);
  }
  .active .num {
    border-color: transparent;
    background: var(--accent-fill);
    color: var(--on-accent);
  }
  .done {
    color: var(--success-text);
  }
  .done .num {
    border-color: var(--success-border);
    background: var(--success-soft);
    color: var(--success-text);
  }
  .net {
    display: flex;
    flex-shrink: 0;
    align-items: center;
    justify-content: center;
    gap: var(--space-3);
    padding: var(--space-2) var(--space-4);
    border-bottom: var(--hairline) solid var(--warn-border);
    background: var(--accent-warn-soft);
    color: var(--warn-text);
    font-size: var(--text-sm);
  }
  .net.offline {
    border-color: var(--danger-border);
    background: var(--danger-soft);
    color: var(--danger-text);
  }
  .wait {
    display: flex;
    flex: 1;
    align-items: center;
    justify-content: center;
    padding: var(--space-4);
  }
  @media (max-width: 799px) {
    header {
      min-height: 54px;
      padding: 8px 12px 8px 16px;
    }
    .brand > span {
      display: none;
    }
    /* Still read aloud. */
    li {
      position: relative;
    }
    .label {
      position: absolute;
      width: 1px;
      height: 1px;
      overflow: hidden;
      clip-path: inset(50%);
    }
    li + li::before {
      width: 10px;
    }
  }
</style>
