<script lang="ts">
  import type { ProcessInfo } from "../proto/ProcessInfo";
  import { processes } from "../stores";
  import Button from "../ui/Button.svelte";
  import Modal from "../ui/Modal.svelte";
  import { showError } from "../ui/toast.svelte";
  import { t } from "./messages";

  /** The sidebar of a wide screen, or the top bar of a narrow one. */
  let { place }: { place: "sidebar" | "topbar" } = $props();

  let open = $state(false);
  /** Whose last lines are shown. */
  let shown = $state<number | null>(null);
  let lines = $state("");
  let now = $state(Date.now());
  /** One action at a time: a second click does nothing. */
  let sending = $state(false);

  $effect(() => {
    if (processes.list.length === 0) open = false;
  });

  // Durations and lines stay current while the window is open.
  $effect(() => {
    if (!open) return;
    const read = () => {
      now = Date.now();
      const number = shown;
      if (number === null) return;
      void processes.output(number).then(
        (text) => {
          if (shown === number) lines = text;
        },
        () => {},
      );
    };
    read();
    const timer = setInterval(read, 1500);
    return () => clearInterval(timer);
  });

  function duration(p: ProcessInfo) {
    const seconds = Math.max(0, (p.ended ?? Math.floor(now / 1000)) - p.started);
    if (seconds < 60) return `${seconds} s`;
    const minutes = Math.floor(seconds / 60);
    return minutes < 60 ? `${minutes} min` : `${Math.floor(minutes / 60)} h ${minutes % 60} min`;
  }

  function stateOf(p: ProcessInfo) {
    if (p.state === "running") return t("process_running");
    if (p.state === "stopped") return t("process_stopped");
    return t("process_exited", { code: p.code ?? "?" });
  }

  function show(number: number) {
    lines = "";
    shown = shown === number ? null : number;
  }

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
</script>

{#if processes.list.length > 0}
  <div class={place}>
    <Button block={place === "sidebar"} onclick={() => (open = true)}>
      {t(place === "topbar" ? "processes_short" : "processes")}
      {#if processes.running > 0}
        <span class="count">{processes.running}</span>
      {/if}
    </Button>
  </div>

  {#if open}
    <Modal title={t("processes")} wide onclose={() => (open = false)}>
      <ul>
        {#each processes.list as p (p.number)}
          <li aria-label="p{p.number}">
            <code>{p.command}</code>
            <p>
              p{p.number} · {p.bot} · {stateOf(p)} · {duration(p)}<br />
              {p.project}
            </p>
            <div class="actions">
              <Button small onclick={() => show(p.number)}>{t("process_lines")}</Button>
              {#if p.state === "running"}
                <Button small variant="danger" busy={sending} onclick={() => act(() => processes.stop(p.number))}>
                  {t("process_stop")}
                </Button>
              {:else}
                <Button small busy={sending} onclick={() => act(() => processes.restart(p.number))}>
                  {t("process_restart")}
                </Button>
                <Button small busy={sending} onclick={() => act(() => processes.forget(p.number))}>
                  {t("process_clear")}
                </Button>
              {/if}
            </div>
            {#if shown === p.number}
              <pre>{lines}</pre>
            {/if}
          </li>
        {/each}
      </ul>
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
  .count {
    color: var(--accent);
    font-weight: 700;
  }
  ul {
    display: flex;
    flex-direction: column;
    gap: var(--space-4);
    margin: 0;
    padding: 0;
    list-style: none;
    overflow-wrap: anywhere;
  }
  p {
    margin: var(--space-1) 0 var(--space-2);
    color: var(--text-2);
    font-size: var(--text-sm);
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
  }
  pre {
    max-height: 40vh;
    overflow: auto;
    margin: var(--space-2) 0 0;
    padding: var(--space-2);
    border-radius: var(--radius-sm);
    border: 1px solid var(--border);
    background: var(--recessed);
    box-shadow: var(--recess-shadow);
    font-family: var(--font-mono);
    font-size: var(--text-xs);
    white-space: pre-wrap;
  }
</style>
