<script lang="ts">
  import Avatar from "../../lib/avatar/Avatar.svelte";
  import { router } from "../../lib/router/router.svelte";
  import { bots, conversations, session } from "../../lib/stores";
  import {
    Button,
    EmptyState,
    ModelSelect,
    Page,
    showError,
    Spinner,
    type ModelChoice,
  } from "../../lib/ui";
  import FolderPicker from "./FolderPicker.svelte";
  import { t } from "./messages";

  let picked = $state<string | null>(null);
  let path = $state("");
  let busy = $state(false);
  let model = $state.raw<ModelChoice | undefined>();
  let botModel = $state<string | undefined>();

  // Preselected: the bot talked to last, else the first. Settled once, so that
  // it does not change under the user when the list moves.
  $effect(() => {
    if (picked && bots.names.includes(picked)) return;
    if (!bots.loaded || !conversations.loaded) return;
    const last = conversations.list[0]?.bot;
    picked = (last && bots.names.includes(last) ? last : bots.names[0]) ?? null;
  });
  const bot = $derived(picked && bots.names.includes(picked) ? picked : bots.names[0]);

  // Bots may have been created from elsewhere.
  $effect(() => {
    if (session.status === "open") void bots.refresh().catch(showError);
  });

  // The model the conversation would get without a choice of its own.
  $effect(() => {
    const name = bot;
    botModel = undefined;
    if (!name || session.status !== "open" || !session.can("bot.get")) return;
    let current = true;
    bots
      .get(name)
      .then((d) => current && (botModel = d.spec.model))
      .catch(() => {});
    return () => {
      current = false;
    };
  });

  async function start(event: SubmitEvent) {
    event.preventDefault();
    if (!bot || busy) return;
    busy = true;
    const folder = path.trim();
    try {
      const created = await conversations.create(
        bot,
        folder && folder !== session.info?.default_folder ? folder : undefined,
        model,
      );
      router.navigate(`/c/${created.id}`, { replace: true });
    } catch (e) {
      showError(e);
    } finally {
      busy = false;
    }
  }
</script>

<Page title={t("new_title")} back="/">
  {#if !bots.loaded}
    <div class="center"><Spinner /></div>
  {:else if bots.names.length === 0}
    <EmptyState title={t("no_bot_title")} message={t("no_bot_message")}>
      {#if session.can("bot.create")}
        <Button variant="primary" onclick={() => router.navigate("/bots/new")}>
          {t("create_bot")}
        </Button>
      {/if}
    </EmptyState>
  {:else}
    <form id="new-conversation" onsubmit={start}>
      <fieldset>
        <legend>{t("pick_bot")}</legend>
        <div class="bots">
          {#each bots.names as name (name)}
            <label class:selected={name === bot}>
              <input
                type="radio"
                name="bot"
                value={name}
                checked={name === bot}
                onchange={() => (picked = name)}
              />
              <Avatar bot={name} size={28} />
              <span>{name}</span>
            </label>
          {/each}
        </div>
      </fieldset>
      {#if session.can("conversation.set_model")}
        <ModelSelect value={model} inherited={botModel} onchange={(v) => (model = v)} />
      {/if}
      <FolderPicker bind:path />
    </form>
  {/if}

  {#snippet footer()}
    {#if bot}
      <Button
        type="submit"
        form="new-conversation"
        variant="primary"
        block
        {busy}
        disabled={!session.can("conversation.create")}
      >
        {t("start_chat")}
      </Button>
    {/if}
  {/snippet}
</Page>

<style>
  .center {
    display: flex;
    justify-content: center;
    padding: var(--v-space-6);
  }
  form {
    display: flex;
    flex-direction: column;
    gap: var(--v-space-6);
  }
  fieldset {
    min-width: 0;
    margin: 0;
    padding: 0;
    border: 0;
  }
  legend {
    margin-bottom: var(--v-space-3);
    padding: 0;
    font-size: var(--v-text-lg);
    font-weight: 700;
  }
  .bots {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(140px, 1fr));
    gap: var(--v-space-2);
  }
  label {
    position: relative;
    display: flex;
    align-items: center;
    gap: var(--v-space-2);
    min-height: 52px;
    padding: var(--v-space-2) var(--v-space-3);
    border: 1px solid var(--v-border);
    border-radius: var(--v-radius-md);
    background: var(--v-glass);
    font-weight: 600;
    cursor: pointer;
  }
  label span {
    min-width: 0;
    overflow-wrap: anywhere;
  }
  label.selected {
    border-color: var(--v-accent);
    background: var(--v-accent-soft);
  }
  label:focus-within {
    outline: 2px solid var(--v-accent);
    outline-offset: 2px;
  }
  /* Kept for the keyboard and screen readers; the card shows the choice. */
  input {
    position: absolute;
    opacity: 0;
    pointer-events: none;
  }
</style>
