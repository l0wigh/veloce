<script lang="ts">
  import { formatTime, isOne } from "../../lib/i18n";
  import type { McpAuthorize, McpEditable, McpServerInfo, McpState, McpTestResult } from "../../lib/rpc/mcp";
  import { client, session } from "../../lib/stores";
  import {
    Button, Card, Checkbox, Chip, confirm, errorText, Input, Modal, Notice, Icon, showError,
    Spinner, toasts,
  } from "../../lib/ui";
  import McpForm from "./McpForm.svelte";
  import McpTestView from "./McpTestView.svelte";
  import { applyState, authorizeUrlAllowed, isUnknown, projectBots, stateTone } from "./mcp";
  import SettingsPage from "./SettingsPage.svelte";
  import { t } from "./mcp-messages";

  let servers = $state.raw<McpServerInfo[] | null>(null);
  let failed = $state("");
  /** Every bot, and whether a project declares it. */
  let bots = $state.raw<{ name: string; project: boolean }[]>([]);
  /** The form that is open: a server to change, or `null` for a new one. */
  let form = $state.raw<{ server: McpEditable | null } | null>(null);
  /** Sign-ins begun and not finished, by server. */
  let signing = $state<Record<string, McpAuthorize & { pasted: string; busy: boolean; error: string }>>({});
  let tested = $state.raw<{ name: string; result: McpTestResult | null } | null>(null);
  let busy = $state.raw<Record<string, boolean>>({});

  const taken = $derived((servers ?? []).map((s) => s.name));

  async function load() {
    failed = "";
    try {
      servers = (await client.call("mcp.list")).servers;
    } catch (e) {
      failed = errorText(e);
    }
  }

  async function loadBots() {
    try {
      const names = await client.call("bot.list");
      bots = await Promise.all(
        names.map((name) =>
          client.call("bot.get", { bot: name }).then(
            (d) => ({ name, project: d.project }),
            () => ({ name, project: false }),
          ),
        ),
      );
    } catch {
      // The list of servers is still useful without it.
    }
  }

  function heard(state: McpState) {
    if (servers && isUnknown(servers, state)) void load();
    else if (servers) servers = applyState(servers, state);
    if (state.result) {
      const keys = {
        connected: "toast_connected",
        denied: "toast_denied",
        failed: "toast_failed",
        signed_out: "toast_signed_out",
      } as const;
      const key = keys[state.result as keyof typeof keys];
      if (key) toasts.show(t(key, { name: state.name }), state.result === "connected" || state.result === "signed_out" ? "ok" : "danger");
      if (state.result !== "failed") dropSigning(state.name);
    }
  }

  $effect(() => {
    if (!session.can("mcp.list")) return;
    void load();
    void loadBots();
    const stopHearing = client.onNotification((n) => n.method === "mcp.state" && heard(n.params));
    // After a lost connection nothing was heard: look again.
    const stopReady = client.onReady(() => {
      void load();
      void loadBots();
    });
    return () => {
      stopHearing();
      stopReady();
    };
  });

  function dropSigning(name: string) {
    const { [name]: _gone, ...rest } = signing;
    signing = rest;
  }

  const working = (name: string, on: boolean) => (busy = { ...busy, [name]: on });

  async function edit(server: McpServerInfo | null) {
    if (!server) {
      form = { server: null };
      return;
    }
    try {
      form = { server: await client.call("mcp.get", { name: server.name }) };
    } catch (e) {
      showError(e);
    }
  }

  async function test(server: McpServerInfo) {
    tested = { name: server.name, result: null };
    try {
      tested = { name: server.name, result: await client.call("mcp.test", { name: server.name }) };
    } catch (e) {
      tested = { name: server.name, result: { ok: false, error: errorText(e) } };
    }
  }

  async function remove(server: McpServerInfo) {
    const mine = server.bots.map((b) => b.name);
    const project = projectBots(server.bots);
    const lines = [t("delete_text")];
    if (mine.length) lines.push(t("delete_bots", { bots: mine.join(", ") }));
    if (project.length) lines.push(t("delete_project", { bots: project.join(", ") }));
    if (server.auth === "oauth") lines.push(t("delete_oauth"));
    const ok = await confirm({
      title: t("delete_title", { name: server.name }),
      message: lines.join(" "),
      confirmLabel: t("remove"),
      danger: true,
    });
    if (!ok) return;
    working(server.name, true);
    try {
      const done = await client.call("mcp.delete", { name: server.name });
      toasts.show(t("removed", { name: server.name }), "ok");
      if (done.message) toasts.show(done.message, "danger");
    } catch (e) {
      showError(e);
    } finally {
      working(server.name, false);
      await load();
    }
  }

  async function enable(server: McpServerInfo, bot: string, on: boolean) {
    try {
      await client.call("mcp.enable", { server: server.name, bot, on });
    } catch (e) {
      showError(e);
    }
    await load();
  }

  async function signIn(server: McpServerInfo) {
    working(server.name, true);
    try {
      const start = await client.call("mcp.oauth.start", { name: server.name });
      if (!authorizeUrlAllowed(start.authorize_url)) {
        showError(new Error(t("bad_authorize")));
        return;
      }
      signing = { ...signing, [server.name]: { ...start, pasted: "", busy: false, error: "" } };
      // Some browsers refuse a window opened after a wait: the link stays below.
      window.open(start.authorize_url, "_blank", "noopener");
    } catch (e) {
      showError(e);
    } finally {
      working(server.name, false);
    }
  }

  async function signOut(server: McpServerInfo) {
    working(server.name, true);
    try {
      const done = await client.call("mcp.oauth.logout", { name: server.name });
      if (done.message) toasts.show(done.message, "danger");
    } catch (e) {
      showError(e);
    } finally {
      working(server.name, false);
      await load();
    }
  }

  async function paste(server: McpServerInfo) {
    const pending = signing[server.name];
    if (!pending) return;
    signing = { ...signing, [server.name]: { ...pending, busy: true, error: "" } };
    try {
      await client.call("mcp.oauth.paste", { name: server.name, url: pending.pasted.trim() });
      dropSigning(server.name);
      await load();
    } catch (e) {
      signing = { ...signing, [server.name]: { ...pending, busy: false, error: errorText(e) } };
    }
  }

  function stateLine(server: McpServerInfo): string {
    if (server.state === "failed") return t("failed_why", { error: server.error ?? "?" });
    if (server.state === "ready" && server.tools !== null) {
      const tokens = (server.tokens ?? 0).toLocaleString();
      return isOne(server.tools)
        ? t("tools_one", { tokens })
        : t("tools_many", { tools: server.tools, tokens });
    }
    return server.state === "idle" ? t("idle_help") : "";
  }

  function oauthLine(server: McpServerInfo): string {
    const o = server.oauth;
    if (!o?.connected) return "";
    return o.expires_at ? t("signed_in_until", { when: formatTime(o.expires_at) }) : t("signed_in");
  }

  /** The state comes with the list: ask again. */
  function saved() {
    void load();
  }
</script>

<SettingsPage title={t("title")}>
  <p class="muted">{t("help")}</p>
  {#if !session.can("mcp.list")}
    {#if session.info}<p>{t("unsupported")}</p>{/if}
  {:else if failed}
    <Notice tone="danger" role="alert">
      {failed}
      {#snippet action()}<Button small onclick={load}>{t("retry")}</Button>{/snippet}
    </Notice>
  {:else if !servers}
    <Spinner />
  {:else}
    {#if !servers.length}<p class="muted">{t("none")}</p>{/if}
    {#each servers as server (server.name)}
      <Card data-server={server.name}>
        <div class="stack">
          <div class="row head">
            <strong class="grow name">{server.name}</strong>
            <Chip>{t(server.transport)}</Chip>
            <Chip tone={stateTone(server.state)}>{t(`state_${server.state === "deleted" ? "idle" : server.state}`)}</Chip>
          </div>
          {#if server.target}<p class="muted mono target">{server.target}</p>{/if}
          {#if stateLine(server)}
            <p class={server.state === "failed" ? "line bad" : "line muted"}>{stateLine(server)}</p>
          {/if}
          {#if oauthLine(server)}<p class="line muted">{oauthLine(server)}</p>{/if}

          {#if server.auth === "oauth"}
            <div class="row actions">
              {#if server.oauth?.connected}
                <Button small busy={busy[server.name]} onclick={() => signOut(server)}>{t("signout")}</Button>
              {:else}
                <Button small variant="primary" busy={busy[server.name]} onclick={() => signIn(server)}>
                  {server.state === "reconnect" ? t("resignin") : t("signin")}
                </Button>
              {/if}
            </div>
          {/if}
          {#if signing[server.name]}
            {@const pending = signing[server.name]}
            <div class="stack signing">
              <p class="muted">{t("signing_help")}</p>
              <div>
                <Button small onclick={() => window.open(pending.authorize_url, "_blank", "noopener")}>
                  {t("open_page")}
                </Button>
              </div>
              {#if pending.paste}
                <p class="muted">{t("paste_help")}</p>
                <Input
                  label={t("paste_label")}
                  autocapitalize="off"
                  autocomplete="off"
                  spellcheck={false}
                  mono
                  bind:value={pending.pasted}
                  error={pending.error || undefined}
                />
                <div>
                  <Button small variant="primary" busy={pending.busy} disabled={!pending.pasted.trim()} onclick={() => paste(server)}>
                    {t("paste_finish")}
                  </Button>
                </div>
              {/if}
            </div>
          {/if}

          {#if bots.length}
            <fieldset class="bots">
              <legend>{t("bots")}</legend>
              {#each bots as bot (bot.name)}
                <Checkbox
                  label={bot.project ? t("project_bot", { name: bot.name }) : bot.name}
                  checked={server.bots.some((b) => b.name === bot.name)}
                  onchange={(on) => enable(server, bot.name, on)}
                />
              {/each}
            </fieldset>
          {/if}

          <div class="row actions">
            <Button small onclick={() => test(server)}>{t("test")}</Button>
            <Button small onclick={() => edit(server)}>
              <Icon name="edit" /> {t("edit")}
            </Button>
            <Button small variant="danger" busy={busy[server.name]} onclick={() => remove(server)}>
              <Icon name="trash" /> {t("remove")}
            </Button>
          </div>
        </div>
      </Card>
    {/each}
    {#if session.can("mcp.save")}
      <div><Button onclick={() => edit(null)}>{t("add")}</Button></div>
    {/if}
  {/if}
</SettingsPage>

{#if form}
  <McpForm server={form.server} {taken} onclose={() => (form = null)} onsaved={saved} />
{/if}

{#if tested}
  <Modal title={t("test_title", { name: tested.name })} onclose={() => (tested = null)} wide>
    <McpTestView result={tested.result} busy={!tested.result} />
    {#snippet actions()}<Button onclick={() => (tested = null)}>{t("close")}</Button>{/snippet}
  </Modal>
{/if}

<style>
  .grow {
    flex: 1;
    min-width: 0;
  }
  .head {
    flex-wrap: wrap;
  }
  .name,
  .target {
    overflow-wrap: anywhere;
  }
  .target,
  .line {
    margin: 0;
  }
  .line {
    font-size: var(--text-sm);
  }
  .bad {
    color: var(--danger-text);
  }
  .actions {
    flex-wrap: wrap;
  }
  .signing {
    padding: var(--space-3);
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
  }
  .signing p {
    margin: 0;
  }
  .bots {
    margin: 0;
    padding: var(--space-3);
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
    min-width: 0;
  }
  legend {
    padding: 0 var(--space-2);
    font-size: var(--text-xs);
    color: var(--text-2);
  }
</style>
