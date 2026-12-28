<script lang="ts">
  // The first-run assistant: the frame around the steps.
  import type { Component } from "svelte";
  import { router } from "../../lib/router/router.svelte";
  import { session } from "../../lib/stores";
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

  // A link to a step that cannot be shown yet: the address follows.
  $effect(() => {
    const path = step === "welcome" ? "/setup" : `/setup/${step}`;
    if (router.path.startsWith("/setup") && router.path !== path) {
      router.navigate(path, { replace: true });
    }
  });

  async function quit() {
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
        role="progressbar"
        aria-valuemin={1}
        aria-valuemax={STEPS.length}
        aria-valuenow={index + 1}
        aria-valuetext={t("progress", {
          n: index + 1,
          total: STEPS.length,
          label: t(`step_${STEPS[index]}`),
        })}
      >
        {#each STEPS as name, i (name)}
          <li class:active={i === index} class:done={i < index}>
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
    padding-top: env(safe-area-inset-top, 0px);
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
    .label,
    .brand > span {
      display: none;
    }
    li + li::before {
      width: 10px;
    }
  }
</style>
