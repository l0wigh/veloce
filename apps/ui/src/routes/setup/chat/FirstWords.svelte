<script lang="ts">
  // The welcome of the first conversation. Words of the interface, not of the
  // model: nothing is sent nor stored until a suggestion is picked.
  import { chats, session } from "../../../lib/stores";
  import { Avatar, BotFrame, Button, errorText, Notice } from "../../../lib/ui";
  import { net } from "../net.svelte";
  import { once } from "./first";
  import { t } from "./messages";

  let { id, bot, onsent }: { id: number; bot: string; onsent: () => void } = $props();

  const IDEAS = ["introduce", "week", "write", "folder"] as const;
  const single = once();
  let sending = $state<string | null>(null);
  let problem = $state("");

  async function send(idea: (typeof IDEAS)[number]) {
    if (!net.ok) return;
    try {
      // One key for all: a second suggestion does not follow the first.
      const done = await single("welcome", () => {
        sending = idea;
        problem = "";
        return chats.send(id, t(idea));
      });
      if (done) onsent();
    } catch (e) {
      sending = null;
      problem = t("not_sent", { error: errorText(e) });
    }
  }
</script>

<div class="welcome">
  <BotFrame size="xl" {bot}><Avatar {bot} size={36} /></BotFrame>
  <h2>{t("hello", { bot })}</h2>
  <p>{t("welcome")}</p>
  {#if session.can("message.send")}
    <ul aria-label={t("suggestions")}>
      {#each IDEAS as idea (idea)}
        <li>
          <Button block class="idea" busy={sending === idea} disabled={!net.ok || sending !== null} onclick={() => send(idea)}>
            {t(idea)}
          </Button>
        </li>
      {/each}
    </ul>
    {#if !net.ok}<p role="status">{t("offline")}</p>{/if}
    {#if problem}<Notice tone="danger" role="alert">{problem}</Notice>{/if}
  {/if}
</div>

<style>
  .welcome {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: var(--space-3);
    padding: var(--space-5) 0;
    text-align: center;
  }
  p {
    color: var(--text-2);
  }
  ul {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(100%, 240px), 1fr));
    gap: var(--space-2);
    width: 100%;
    margin: 0;
    padding: 0;
    list-style: none;
  }
  li {
    display: flex;
  }
  /* A sentence, on as many lines as it needs. */
  li :global(.key.idea) {
    white-space: normal;
    text-align: center;
  }
</style>
