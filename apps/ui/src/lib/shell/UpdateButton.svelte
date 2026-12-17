<script lang="ts">
  import { router } from "../router/router.svelte";
  import { conversations, processes, session, updates } from "../stores";
  import Button from "../ui/Button.svelte";
  import Modal from "../ui/Modal.svelte";
  import Spinner from "../ui/Spinner.svelte";
  import { showError, toasts } from "../ui/toast.svelte";
  import { t } from "./messages";

  const COMMAND = "veloce update";

  /** The sidebar of a wide screen, or the top bar of a narrow one. */
  let { place }: { place: "sidebar" | "topbar" } = $props();

  let open = $state(false);
  let sending = $state(false);

  const status = $derived(updates.status);
  const shown = $derived(!!status && status.state !== "idle" && session.can("update.install"));
  const busy = $derived(conversations.list.filter((c) => conversations.state(c.id) !== "idle"));
  const offered = $derived(status?.offered ?? "");

  // Not to open by itself at the next version.
  $effect(() => {
    if (!shown) open = false;
  });

  async function act(action: () => Promise<unknown>) {
    sending = true;
    try {
      await action();
    } catch (e) {
      showError(e);
    } finally {
      sending = false;
    }
  }

  async function copy() {
    try {
      await navigator.clipboard.writeText(COMMAND);
      toasts.show(t("update_copied"), "ok");
    } catch {
      // No clipboard without HTTPS: the command can be selected.
    }
  }
</script>

{#if shown && status}
  <div class={place}>
    <Button small={place === "topbar"} block={place === "sidebar"} onclick={() => (open = true)}>
      {t("update")}
    </Button>
  </div>

  {#if open}
    <Modal title={t("update_title")} onclose={() => (open = false)}>
      {#if offered}
        <p>{t("update_versions", { current: status.current, offered })}</p>
      {/if}
      {#if status.state === "failed"}
        <p class="failed" role="alert">{t("update_failed", { error: status.error ?? "" })}</p>
      {/if}
      {#if processes.running > 0}
        <p>{t("update_processes", { n: processes.running })}</p>
      {/if}
      {#if status.how === "manual"}
        <p>{t("update_manual")}</p>
        <div class="command">
          <code>{COMMAND}</code>
          <Button small onclick={copy}>{t("update_copy")}</Button>
        </div>
      {:else if status.state === "installing" || status.state === "restarting"}
        <p class="progress" role="status">
          <Spinner size={16} />
          {status.state === "installing"
            ? t("update_installing", { offered })
            : t("update_restarting")}
        </p>
      {:else}
        {#if status.state === "waiting"}
          <p role="status">{t("update_waiting")}</p>
        {/if}
        {#if busy.length > 0}
          <p>{t("update_busy")}</p>
          <ul>
            {#each busy as c (c.id)}
              <li>
                <strong>{c.bot}</strong>
                <a href="/c/{c.id}" onclick={(e) => (router.follow(e), (open = false))}>
                  {c.title || t("untitled")}
                </a>
              </li>
            {/each}
          </ul>
        {/if}
      {/if}

      {#snippet actions()}
        {#if status.how === "service" && status.state === "waiting"}
          <Button busy={sending} onclick={() => act(() => updates.cancel())}>
            {t("update_cancel")}
          </Button>
        {:else if status.how === "service" && ["available", "failed"].includes(status.state)}
          <Button
            variant="primary"
            busy={sending}
            onclick={() => act(() => updates.install(busy.length ? "idle" : "now"))}
          >
            {status.state === "failed"
              ? t("update_retry")
              : busy.length
                ? t("update_when_idle")
                : t("update_now")}
          </Button>
        {/if}
      {/snippet}
    </Modal>
  {/if}
{/if}

<style>
  .topbar {
    display: none;
  }
  @media (max-width: 799px) {
    .sidebar {
      display: none;
    }
    .topbar {
      display: block;
    }
  }
  p {
    margin: 0 0 var(--v-space-3);
    overflow-wrap: anywhere;
  }
  .failed {
    color: var(--v-danger);
  }
  .progress,
  .command {
    display: flex;
    align-items: center;
    gap: var(--v-space-3);
  }
  code {
    user-select: all;
  }
  ul {
    margin: 0;
    padding-left: var(--v-space-4);
    overflow-wrap: anywhere;
  }
</style>
