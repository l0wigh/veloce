<script lang="ts">
  // The first bot: its look, name, personality, model and autonomy. With
  // `changing`, only another model for a bot that exists.
  import { onDestroy, untrack } from "svelte";
  import Avatar from "../../lib/avatar/Avatar.svelte";
  import { ACCENT_COLORS, BODY_COLORS, defaultLook, SILHOUETTES } from "../../lib/avatar/look";
  import type { Profile } from "../../lib/proto/Profile";
  import { bots, chats, client, conversations, prefs, session } from "../../lib/stores";
  import { BotFrame, Card, confirm, errorText, Input, Notice } from "../../lib/ui";
  import { nameProblem, PROFILES } from "../bots/form";
  import { t as botText } from "../bots/messages";
  import PolicyPicker from "../bots/PolicyPicker.svelte";
  import { toName } from "../settings/helpers";
  import {
    changeAi, createFirst, firstBot, freeName, isPending, overwrites, shownPersona, shownProfile,
  } from "./bot/logic";
  import { t } from "./bot/messages";
  import ModelField from "./bot/ModelField.svelte";
  import { PERSONALITIES, PROFILE_IDS, type ProfileId } from "./bot/profiles";
  import ChoiceCard from "./ChoiceCard.svelte";
  import { flow } from "./flow.svelte";
  import { arrows } from "./focus";
  import StepLayout from "./StepLayout.svelte";

  const changing = untrack(() => flow.saved.changing);
  const draft = $derived(flow.saved.draft);

  let model = $state("");
  let busy = $state(false);
  let error = $state("");
  let errorBox = $state<HTMLElement>();
  let alive = true;
  onDestroy(() => (alive = false));

  const pending = $derived(isPending(flow.saved, bots.names));
  const taken = $derived(
    [...bots.names, ...Object.keys(bots.broken)].filter((n) => !(pending && n === flow.saved.bot)),
  );
  const typed = $derived(draft.name ?? freeName("velo", taken));
  const name = $derived(toName(typed));
  // While creating, the new bot is in the list: that is not a problem.
  const problem = $derived(busy ? null : nameProblem(name, taken));
  const look = $derived(draft.appearance ?? defaultLook(name || "?"));
  const profile = $derived(shownProfile(draft));
  const persona = $derived(shownPersona(draft, prefs.locale));
  const policy = $derived(PROFILES.find((p) => p === draft.policy) ?? "smart");

  $effect(() => errorBox?.scrollIntoView({ block: "nearest" }));

  async function pickProfile(id: ProfileId) {
    if (overwrites(draft)) {
      const sure = await confirm({
        title: t("replace_title"),
        message: t("replace_message", { profile: PERSONALITIES[prefs.locale][id].label }),
        confirmLabel: t("replace_confirm"),
      });
      if (!sure || !alive) return;
    }
    flow.draft({ profile: id });
  }

  async function change() {
    const { bot, conversation, provider } = flow.saved;
    await changeAi(
      {
        get: (b) => bots.get(b),
        update: (spec, text, base) => bots.update(spec, text, base),
        hasOwnModel: async (id) => {
          if (!session.can("conversation.set_model")) return false;
          if (!conversations.get(id)) await conversations.refresh();
          const found = conversations.get(id);
          return !!(found?.provider || found?.model);
        },
        useBotModel: async (id) => {
          await conversations.setModel(id, undefined);
          chats.open(id);
        },
      },
      bot,
      conversation,
      provider,
      model,
    );
    if (alive) flow.back();
  }

  async function create() {
    const bot = name;
    const text = persona.trim();
    const spec = firstBot({
      name: bot,
      provider: flow.saved.provider,
      model,
      policy,
      appearance: draft.appearance,
      persona: text,
    });
    if (policy === "yolo") {
      const sure = await confirm({
        title: botText("yolo_title"),
        message: botText("yolo_warning"),
        confirmLabel: botText("yolo_confirm"),
        danger: true,
      });
      if (!sure || !alive) return;
    }
    // Kept as shown, so that a later try names the same bot.
    flow.draft({ name: typed });
    const id = await createFirst(
      {
        get: (b) => bots.get(b),
        create: (s, p) => bots.create(s, p),
        update: (s, p, base) => bots.update(s, p, base),
        conversation: (b) => conversations.create(b),
        created: (b) => flow.set({ bot: b, conversation: null }),
        alive: () => alive,
      },
      spec,
      text,
      pending && flow.saved.bot === bot && session.can("bot.update"),
    );
    if (id !== null) flow.finish(bot, id);
  }

  async function submit() {
    if (busy || !model || (!changing && problem)) return;
    busy = true;
    error = "";
    try {
      await (changing ? change() : create());
    } catch (e) {
      // The list may know better now: a name just taken, a bot just made.
      if (!changing) await bots.refresh().catch(() => {});
      error = errorText(e);
    }
    busy = false;
  }

  const setPolicy = (value: Profile) => flow.draft({ policy: value });
</script>

<StepLayout
  title={t(changing ? "change_title" : "title")}
  lead={changing ? t("change_lead", { bot: flow.saved.bot }) : t("lead")}
  back="connect"
  nextLabel={t(changing ? "change_confirm" : "create")}
  onnext={submit}
  disabled={!model || (!changing && !!problem)}
  {busy}
>
  <fieldset disabled={busy}>
    {#if !changing}
      <Card>
        <div class="stack">
          <span class="label">{t("look")}</span>
          <div class="looks">
            <BotFrame size="lg" {look}><Avatar bot={name || "?"} {look} size={28} /></BotFrame>
            <div class="row wrap" role="group" aria-label={t("shapes")}>
              {#each SILHOUETTES as shape, n (shape.id)}
                {@const drawn = { ...look, grid: [...shape.rows] }}
                {@const on = look.grid.join() === shape.rows.join()}
                <button
                  type="button"
                  class="pick"
                  class:on
                  aria-label={botText("shape", { n: n + 1 })}
                  aria-pressed={on}
                  onclick={() => flow.draft({ appearance: drawn })}
                >
                  <Avatar bot={name || "?"} look={drawn} size={28} />
                </button>
              {/each}
            </div>
            <div class="row wrap" role="group" aria-label={t("colors")}>
              {#each BODY_COLORS as color, i (color)}
                {@const on = look.body.toLowerCase() === color.toLowerCase()}
                <button
                  type="button"
                  class="pick"
                  class:on
                  aria-label={t(`color_${i as 0 | 1 | 2 | 3 | 4 | 5}`)}
                  aria-pressed={on}
                  onclick={() =>
                    flow.draft({ appearance: { ...look, body: color, accent: ACCENT_COLORS[i] } })}
                >
                  <span class="dot" style:background={color}></span>
                </button>
              {/each}
            </div>
          </div>
          <Input
            label={t("name")}
            maxlength={40}
            autocomplete="off"
            autocapitalize="off"
            spellcheck={false}
            bind:value={() => typed, (v) => flow.draft({ name: String(v) })}
            error={problem ? botText(problem === "empty" ? "name_hint" : `name_${problem}`) : undefined}
            hint={name !== typed ? t("name_used", { name }) : undefined}
          />
          {#if problem && name && name !== typed}
            <p class="muted">{t("name_used", { name })}</p>
          {/if}
        </div>
      </Card>

      <Card>
        <div class="stack">
          <span class="label">{t("profile")}</span>
          <div class="grid" role="radiogroup" aria-label={t("profile")} {@attach arrows}>
            {#each PROFILE_IDS as id (id)}
              <ChoiceCard
                radio
                title={PERSONALITIES[prefs.locale][id].label}
                text={PERSONALITIES[prefs.locale][id].description}
                selected={profile === id}
                tabbable={profile ? profile === id : id === PROFILE_IDS[0]}
                onclick={() => pickProfile(id)}
              />
            {/each}
          </div>
          <Input
            multiline
            label={t("persona")}
            bind:value={() => persona, (v) => flow.draft({ persona: String(v), profile: "" })}
          />
        </div>
      </Card>
    {/if}

    <ModelField bind:model />

    {#if !changing}
      <Card><PolicyPicker bind:value={() => policy, setPolicy} /></Card>
      <p class="muted">{t("afterwards")}</p>
    {/if}
  </fieldset>

  {#if error}
    <div bind:this={errorBox}><Notice tone="danger" role="alert">{error}</Notice></div>
  {/if}
</StepLayout>

<style>
  fieldset {
    display: flex;
    flex-direction: column;
    gap: 20px;
    min-width: 0;
    margin: 0;
    padding: 0;
    border: 0;
  }
  .label {
    font-weight: 600;
  }
  .looks {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-3);
  }
  .wrap {
    flex-wrap: wrap;
    gap: var(--space-2);
  }
  .pick {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: var(--touch);
    height: var(--touch);
    padding: 0;
    border: var(--hairline) solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--canvas);
    cursor: pointer;
  }
  .pick.on {
    border-color: var(--accent);
    background: var(--accent-soft);
  }
  .dot {
    width: 20px;
    height: 20px;
    border-radius: 50%;
  }
  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(100%, 260px), 1fr));
    gap: var(--space-2);
  }
</style>
