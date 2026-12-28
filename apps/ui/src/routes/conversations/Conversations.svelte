<script lang="ts">
  import { router } from "../../lib/router/router.svelte";
  import ProcessesButton from "../../lib/shell/ProcessesButton.svelte";
  import UpdateButton from "../../lib/shell/UpdateButton.svelte";
  import { bots, conversations, session } from "../../lib/stores";
  import {
    Button, confirm, EmptyState, Icon, Loading, Page, Section, showError,
  } from "../../lib/ui";
  import Picker from "../../lib/ui/Picker.svelte";
  import type { Conversation } from "../../lib/proto/Conversation";
  import { flow } from "../setup/flow.svelte";
  import FinishCard from "../setup/finish/FinishCard.svelte";
  import { hasNoBot } from "../setup/finish/logic";
  import ResumeBanner from "../setup/finish/ResumeBanner.svelte";
  import { botCounts, placeOf } from "./format";
  import { t } from "./messages";
  import Row from "./Row.svelte";
  import RenameModal from "./RenameModal.svelte";
  import { byDate, matches } from "./search";

  let filter = $state<string | null>(null);
  let query = $state("");
  let renaming = $state.raw<Conversation | null>(null);
  let now = $state(Date.now());

  const counts = $derived(botCounts(conversations.list));
  // The filtered bot may lose its last conversation.
  const active = $derived(counts.some(([bot]) => bot === filter) ? filter : null);
  const shown = $derived(
    conversations.list.filter(
      (c) =>
        (active === null || c.bot === active) &&
        matches(query, [
          c.title || t("untitled"),
          c.bot,
          placeOf(c.folder, session.info?.default_folder) ?? t("default_folder"),
          c.preview,
        ]),
    ),
  );
  const groups = $derived(byDate(shown, now));
  // "" stands for every bot.
  const choices = $derived([
    {
      options: [
        { value: "", label: `${t("all")} (${conversations.list.length})` },
        ...counts.map(([bot, count]) => ({ value: bot, label: `${bot} (${count})` })),
      ],
    },
  ]);
  const canCreate = $derived(session.can("conversation.create"));
  const noBot = $derived(hasNoBot(bots));

  // Keeps the relative dates true.
  $effect(() => {
    const timer = setInterval(() => (now = Date.now()), 30_000);
    return () => clearInterval(timer);
  });

  async function remove(c: Conversation) {
    const ok = await confirm({
      title: t("delete_title"),
      message: t("delete_message", { title: c.title || t("untitled") }),
      confirmLabel: t("delete"),
      danger: true,
    });
    if (ok) await conversations.remove(c.id).catch(showError);
  }
</script>

<Page title={t("title")}>
  {#snippet actions()}
    <ProcessesButton place="topbar" />
    <UpdateButton place="topbar" />
    {#if canCreate && conversations.list.length > 0}
      <Button variant="primary" onclick={() => router.navigate("/new")}>+ {t("new")}</Button>
    {/if}
  {/snippet}

  {#if conversations.loaded}
    <FinishCard />
  {/if}

  {#if !conversations.loaded}
    <Loading />
  {:else if conversations.list.length === 0}
    {#if noBot && session.can("bot.create")}
      <EmptyState title={t("no_bot_title")} message={t("no_bot_message")}>
        <Button variant="primary" onclick={() => router.navigate("/setup")}>
          {flow.saved.status === "none" ? t("begin_setup") : t("resume_setup")}
        </Button>
        <Button onclick={() => router.navigate("/bots/new")}>{t("own_bot")}</Button>
      </EmptyState>
    {:else}
      <EmptyState title={t("empty_title")} message={t("empty_message")}>
        {#if canCreate}
          <Button variant="primary" onclick={() => router.navigate("/new")}>{t("start")}</Button>
        {/if}
      </EmptyState>
    {/if}
  {:else}
    <ResumeBanner />
    <div class="tools">
      <label class="search">
        <Icon name="search" size={16} />
        <input
          type="search"
          bind:value={query}
          aria-label={t("search")}
          placeholder={t("search")}
          autocomplete="off"
          autocapitalize="off"
          spellcheck="false"
        />
      </label>
      {#if counts.length > 1}
        <Picker
          label={t("filter")}
          icon="bot"
          groups={choices}
          value={active ?? ""}
          onchange={(v) => (filter = v || null)}
        />
      {/if}
    </div>
    {#each groups as { group, items } (group)}
      <Section title={t(group)}>
        <ul>
          {#each items as c (c.id)}
            <Row
              conversation={c}
              state={conversations.state(c.id)}
              {now}
              onrename={session.can("conversation.rename") ? () => (renaming = c) : undefined}
              ondelete={session.can("conversation.delete") ? () => void remove(c) : undefined}
            />
          {/each}
        </ul>
      </Section>
    {/each}
    <!-- Always there, so that a screen reader hears it fill. -->
    <div role="status">
      {#if shown.length === 0}
        <EmptyState title={t("none_title")} message={t("none_message")}>
          <Button
            onclick={() => {
              query = "";
              filter = null;
            }}
          >
            {t("show_all")}
          </Button>
        </EmptyState>
      {/if}
    </div>
  {/if}
</Page>

{#if renaming}
  <RenameModal conversation={renaming} onclose={() => (renaming = null)} />
{/if}

<style>
  .tools {
    display: flex;
    flex-wrap: wrap;
    align-items: flex-end;
    gap: var(--space-3);
  }
  .search {
    position: relative;
    display: flex;
    flex: 1 1 240px;
    align-items: center;
    color: var(--text-3);
  }
  .search > :global(svg) {
    position: absolute;
    left: 11px;
    pointer-events: none;
  }
  input {
    width: 100%;
    min-height: var(--touch);
    padding: 0 var(--space-3) 0 34px;
    border: var(--hairline) solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--canvas);
    color: var(--text-1);
    font-size: var(--text-field);
  }
  input::placeholder {
    color: var(--text-3);
    opacity: 1;
  }
  input:focus {
    border-color: var(--accent);
    outline: var(--hairline) solid var(--accent);
    outline-offset: 0;
  }
  ul {
    margin: 0;
    padding: 0;
    border-top: var(--hairline) solid var(--border);
    list-style: none;
  }
</style>
