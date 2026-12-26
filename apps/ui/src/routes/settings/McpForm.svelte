<script lang="ts">
  import { untrack } from "svelte";
  import { client } from "../../lib/stores";
  import type { McpEditable, McpTestResult } from "../../lib/rpc/mcp";
  import { Button, errorText, Input, Modal, Notice, Icon, Select, toasts } from "../../lib/ui";
  import {
    bearerVariable, emptyForm, fromServer, issueBlock, missingSecrets, secretsOf, toDeclaration,
    toServerName, validate, wasChanged, type McpBlock, type McpForm, type McpIssue, type SecretRow,
  } from "./mcp";
  import Fold from "./Fold.svelte";
  import McpTestView from "./McpTestView.svelte";
  import { t } from "./mcp-messages";

  // Adds a server or changes one. A secret is typed here, sent once, and never
  // shown again: the form only knows whether the server has a value for it.
  let {
    server,
    taken,
    onclose,
    onsaved,
  }: {
    /** The server to change; `null` to add one. */
    server: McpEditable | null;
    /** Names already used. */
    taken: string[];
    onclose: () => void;
    onsaved: (server: McpEditable) => void;
  } = $props();

  // The form starts from the server it is given; it is not given another one.
  const start = untrack(() => server);
  let form = $state<McpForm>(start ? fromServer(start) : emptyForm());
  let revision = $state<string | null>(start?.revision ?? null);
  /** The variables the server holds a value for, as last read. */
  let known = $state(start?.secrets ?? []);
  const holds = (name: string) => known.some((v) => v.name === name && v.set);
  let busy = $state(false);
  let error = $state("");
  let stale = $state(false);
  let testing = $state(false);
  let result = $state.raw<McpTestResult | null>(null);

  const issue = $derived(validate(form, taken));
  const text = (i: McpIssue | null) => (i ? t(`issue_${i}`) : undefined);
  const fieldIssue = (...own: McpIssue[]) => (issue && own.includes(issue) ? text(issue) : undefined);
  /** An empty form is not shown as wrong before anything is typed. */
  const shown = (...own: McpIssue[]) => (touched ? fieldIssue(...own) : undefined);
  let touched = $state(false);
  /** What is open. The limits have good defaults: they are opened on demand. */
  const open = $state<Record<McpBlock | "test", boolean>>({
    connection: true,
    secrets: true,
    limits: false,
    test: true,
  });
  const badBlock = $derived(touched && issue ? issueBlock(issue) : null);
  const bad = (block: McpBlock) => (badBlock === block ? t("block_bad") : "");
  // A field to correct is never left in a folded block.
  $effect(() => {
    if (badBlock) open[badBlock] = true;
  });
  const missing = $derived(missingSecrets(form));

  const kinds = $derived([
    { value: "stdio" as const, label: t("transport_stdio") },
    { value: "http" as const, label: t("transport_http") },
  ]);
  const auths = $derived([
    { value: "none" as const, label: t("auth_none") },
    { value: "bearer" as const, label: t("auth_bearer") },
    { value: "oauth" as const, label: t("auth_oauth") },
  ]);
  const places = $derived([
    { value: "project" as const, label: t("cwd_project") },
    { value: "global" as const, label: t("cwd_global") },
  ]);

  function name(text: string) {
    form.name = toServerName(text);
  }

  function chooseAuth() {
    // A proposed variable, for a person who does not know what to type.
    if (form.auth === "bearer" && !form.bearer.name) form.bearer.name = bearerVariable(form.name);
  }

  function addSecret() {
    form.secrets.push({ name: "", value: "", set: false });
  }

  async function reload() {
    try {
      const fresh = await client.call("mcp.get", { name: form.name });
      form = fromServer(fresh);
      revision = fresh.revision;
      known = fresh.secrets;
      stale = false;
      error = "";
      result = null;
      onsaved(fresh);
    } catch (e) {
      stale = false;
      error = t("gone");
      console.debug(errorText(e));
    }
  }

  async function save() {
    touched = true;
    if (issue) return;
    busy = true;
    error = "";
    const secrets = secretsOf(form);
    try {
      const saved = await client.call("mcp.save", {
        name: form.name,
        config: toDeclaration(form),
        secrets: Object.keys(secrets).length ? secrets : undefined,
        revision: form.existing && revision ? revision : undefined,
      });
      toasts.show(t("saved", { name: form.name }), "ok");
      onsaved(saved);
      onclose();
    } catch (e) {
      error = errorText(e);
      // The server words a stale revision like any other refusal: look again.
      if (form.existing) {
        const current = await client.call("mcp.get", { name: form.name }).catch(() => null);
        if (current && wasChanged(revision, current.revision)) {
          stale = true;
          error = "";
        }
      }
    } finally {
      busy = false;
    }
  }

  async function run() {
    touched = true;
    if (issue && issue !== "name_taken") return;
    testing = true;
    result = null;
    error = "";
    const secrets = secretsOf(form);
    try {
      result = await client.call("mcp.test", {
        name: form.name || undefined,
        config: toDeclaration(form),
        secrets: Object.keys(secrets).length ? secrets : undefined,
      });
    } catch (e) {
      result = { ok: false, error: errorText(e) };
    } finally {
      testing = false;
    }
  }

  const rowState = (row: SecretRow) => (row.set ? t("secret_set") : t("secret_unset"));
</script>

{#snippet secret(row: SecretRow, label: string, nameLabel: string | null, bad: string | undefined, remove?: () => void)}
  <div class="secret">
    {#if nameLabel}
      <Input
        label={nameLabel}
        autocapitalize="off"
        autocomplete="off"
        spellcheck={false}
        mono
        bind:value={row.name}
        oninput={() => (row.set = holds(row.name.trim()))}
        error={bad}
      />
    {/if}
    <Input
      type="password"
      {label}
      autocomplete="new-password"
      autocapitalize="off"
      spellcheck={false}
      mono
      bind:value={row.value}
      placeholder={row.set ? t("secret_keep") : ""}
      hint={row.name.trim() ? `${row.name.trim()} · ${rowState(row)}` : undefined}
    />
    {#if remove}
      <Button small variant="danger" onclick={remove}>
        <Icon name="trash" /> {t("secret_remove")}
      </Button>
    {/if}
  </div>
{/snippet}

<Modal title={server ? t("edit_title", { name: server.name }) : t("new_title")} {onclose} wide>
  <form
    id="mcp-form"
    class="stack"
    novalidate
    onsubmit={(e) => {
      e.preventDefault();
      void save();
    }}
  >
    <Fold title={t("block_connection")} bad={bad("connection")} bind:open={open.connection}>
      <Input
        label={t("name")}
        autocapitalize="off"
        autocomplete="off"
        spellcheck={false}
        value={form.name}
        oninput={(e) => name(e.currentTarget.value)}
        disabled={form.existing}
        error={shown("name", "name_taken")}
        hint={form.existing ? t("name_fixed") : t("name_rule")}
      />
      <Select label={t("transport")} options={kinds} bind:value={form.transport} disabled={form.existing} />
      {#if form.transport === "stdio"}
        <Input
          label={t("command")}
          autocapitalize="off"
          autocomplete="off"
          spellcheck={false}
          mono
          bind:value={form.command}
          error={shown("command", "long")}
          hint={t("command_hint")}
        />
        <Input
          multiline
          rows={3}
          label={t("args")}
          autocapitalize="off"
          spellcheck={false}
          mono
          bind:value={form.args}
          error={shown("args")}
        />
        <Input
          multiline
          rows={2}
          label={t("env")}
          autocapitalize="off"
          spellcheck={false}
          mono
          bind:value={form.env}
          error={shown("env")}
          hint={t("env_hint")}
        />
        <Select label={t("cwd")} options={places} bind:value={form.cwd} />
      {:else}
        <Input
          type="url"
          label={t("url")}
          autocapitalize="off"
          autocomplete="off"
          spellcheck={false}
          mono
          bind:value={form.url}
          error={shown("url")}
          hint={t("url_hint")}
        />
      {/if}
    </Fold>

    <Fold
      title={t(form.transport === "stdio" ? "block_secrets" : "block_auth")}
      bad={bad("secrets")}
      bind:open={open.secrets}
    >
      {#if form.transport === "stdio"}
        <p class="muted small">{t("secrets_hint")}</p>
        {#each form.secrets as row, i (i)}
          {@render secret(
            row,
            t("secret_value"),
            t("secret_name"),
            shown("secret_name", "secret_twice"),
            () => form.secrets.splice(i, 1),
          )}
        {/each}
        <div><Button small onclick={addSecret}><Icon name="plus" /> {t("secret_add")}</Button></div>
      {:else}
        <Select label={t("auth")} options={auths} bind:value={form.auth} onchange={chooseAuth} />
        {#if form.auth === "bearer"}
          {@render secret(form.bearer, t("bearer_value"), t("bearer_name"), shown("bearer_name"))}
        {:else if form.auth === "oauth"}
          <Input
            label={t("client_id")}
            autocapitalize="off"
            autocomplete="off"
            spellcheck={false}
            mono
            bind:value={form.clientId}
          />
          <Input
            label={t("client_secret_name")}
            autocapitalize="off"
            autocomplete="off"
            spellcheck={false}
            mono
            bind:value={form.clientSecret.name}
            oninput={() => (form.clientSecret.set = holds(form.clientSecret.name.trim()))}
            error={shown("client_secret_name")}
          />
          {#if form.clientSecret.name.trim()}
            {@render secret(form.clientSecret, t("client_secret_value"), null, undefined)}
          {/if}
          <Input
            multiline
            rows={2}
            label={t("scopes")}
            autocapitalize="off"
            spellcheck={false}
            mono
            bind:value={form.scopes}
            hint={t("scopes_hint")}
          />
          <p class="muted small">{t("oauth_after")}</p>
        {/if}
      {/if}
    </Fold>

    <Fold title={t("limits")} bad={bad("limits")} bind:open={open.limits}>
      <Input
        inputmode="numeric"
        label={t("timeout")}
        bind:value={form.timeout}
        error={shown("timeout")}
      />
      <Input
        inputmode="numeric"
        label={t("max_output")}
        bind:value={form.maxOutput}
        error={shown("max_output")}
      />
      <Input multiline rows={2} label={t("allow")} spellcheck={false} mono bind:value={form.allow} />
      <Input multiline rows={2} label={t("deny")} spellcheck={false} mono bind:value={form.deny} />
    </Fold>

    <Fold title={t("block_test")} bind:open={open.test}>
      <div class="row">
        <Button onclick={run} busy={testing} disabled={!!issue && issue !== "name_taken" && touched}>
          {t("test")}
        </Button>
        <span class="muted small">{form.transport === "stdio" ? t("test_stdio") : t("test_http")}</span>
      </div>
      {#if testing || result}<McpTestView {result} busy={testing} />{/if}
    </Fold>

    {#if stale}
      <Notice tone="danger" role="alert">
        {t("stale")}
        {#snippet action()}<Button small onclick={reload}>{t("reload")}</Button>{/snippet}
      </Notice>
    {/if}
    {#if error}<Notice tone="danger" role="alert">{error}</Notice>{/if}
    {#if missing.length && touched}
      <p class="muted small">{missing.join(", ")}: {t("secret_unset")}</p>
    {/if}
  </form>
  {#snippet actions()}
    <Button type="submit" form="mcp-form" variant="primary" {busy} disabled={stale || (touched && !!issue)}>
      {t("save")}
    </Button>
  {/snippet}
</Modal>

<style>
  .secret {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    padding-bottom: var(--space-3);
    border-bottom: 1px solid var(--border);
  }
  .small {
    font-size: var(--text-xs);
    margin: 0;
  }
</style>
