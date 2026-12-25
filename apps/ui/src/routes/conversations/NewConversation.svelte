<script lang="ts">
  import Avatar from "../../lib/avatar/Avatar.svelte";
  import { router } from "../../lib/router/router.svelte";
  import { bots, conversations, session } from "../../lib/stores";
  import {
    BotFrame, Button, EmptyState, Input, Loading, ModelSelect, Page, showError, type ModelChoice,
  } from "../../lib/ui";
  import FolderPicker from "./FolderPicker.svelte";
  import { t } from "./messages";

  let picked = $state<string | null>(null);
  let path = $state("");
  let busy = $state(false);
  // The name, pre-filled; left as is, the conversation stays untitled.
  let name = $state(t("untitled"));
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
      const title = name.trim();
      if (title && title !== t("untitled") && session.can("conversation.rename")) {
        await conversations.rename(created.id, title);
      }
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
    <Loading />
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
      {#if session.can("conversation.rename")}
        <Input label={t("name")} bind:value={name} maxlength={120} />
      {/if}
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
              <BotFrame size="md" bot={name}><Avatar bot={name} size={24} /></BotFrame>
              <span class="who">
                <span>{name}</span>
                {#if bots.roles[name]}<small class="muted">{bots.roles[name]}</small>{/if}
              </span>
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
  form {
    display: flex;
    flex-direction: column;
    gap: var(--space-5);
  }
  fieldset {
    min-width: 0;
    margin: 0;
    padding: 0;
    border: 0;
  }
  legend {
    margin-bottom: var(--space-2);
    padding: 0;
    font-size: var(--text-sm);
    font-weight: 600;
  }
  .bots {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(var(--tile-sm), 1fr));
    gap: var(--space-2);
  }
  label {
    position: relative;
    display: flex;
    align-items: center;
    gap: 10px;
    min-height: var(--tile-height);
    padding: var(--space-2) 10px;
    border: var(--hairline) solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--canvas);
    font-size: var(--text-sm);
    font-weight: 600;
    cursor: pointer;
  }
  @media (hover: hover) and (pointer: fine) {
    label:not(.selected):hover {
      background: var(--surface);
    }
  }
  .who {
    display: flex;
    flex-direction: column;
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .who small {
    font-size: var(--text-xs);
    font-weight: 400;
    line-height: 1.3;
  }
  label.selected {
    border-color: var(--accent);
    background: var(--accent-soft);
  }
  label:has(input:focus-visible) {
    outline: var(--focus-width) solid var(--accent);
    outline-offset: var(--focus-offset);
  }
  /* Kept for the keyboard and screen readers; the tile shows the choice. */
  input {
    position: absolute;
    opacity: 0;
    pointer-events: none;
  }
</style>
