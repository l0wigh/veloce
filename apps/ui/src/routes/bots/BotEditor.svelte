<script lang="ts">
  import { tick } from "svelte";
  import type { BotDetails } from "../../lib/proto/BotDetails";
  import type { BotSpec } from "../../lib/proto/BotSpec";
  import { router } from "../../lib/router/router.svelte";
  import { bots, session, voice } from "../../lib/stores";
  import {
    Avatar, BotFrame, Button, Card, Checkbox, confirm, EffortSelect, EmptyState, errorText, Input, Loading, Notice, Page, showError, toasts,
  } from "../../lib/ui";
  import {
    blankSpec, conflicts, rebase, TOOLS, toForm, toSpec, type Form, type Tool,
  } from "./form";
  import { t } from "./messages";
  import { countByTab, problems, tabToFix, type TabId } from "./tabs";
  import AppearanceEditor from "./AppearanceEditor.svelte";
  import EditorTabs from "./EditorTabs.svelte";
  import McpChoice from "./McpChoice.svelte";
  import ModelPicker from "./ModelPicker.svelte";
  import PolicyPicker from "./PolicyPicker.svelte";
  import VoiceChoice from "./VoiceChoice.svelte";

  /** No name: a new bot. */
  let { params }: { params: { name?: string } } = $props();

  // A screen is re-created when the path changes.
  // svelte-ignore state_referenced_locally
  const editing = params.name;

  let original = $state.raw<BotDetails | null>(null);
  let form = $state<Form | null>(null);
  let failure = $state("");
  let models = $state.raw<string[]>([]);
  let tried = $state(false);
  let busy = $state(false);
  let tab = $state<TabId>("identity");
  let element = $state<HTMLFormElement>();
  let asked = false;

  // Once: a reconnection must not undo what is being typed.
  $effect(() => {
    if (asked || !session.info) return;
    asked = true;
    if (!session.can(editing ? "bot.get" : "bot.create")) {
      failure = t("unsupported");
    } else if (editing) {
      bots.get(editing).then(
        (details) => {
          original = details;
          form = toForm(details.spec, details.persona_text ?? "");
        },
        (e) => (failure = errorText(e)),
      );
    } else {
      original = { spec: blankSpec(), project: false };
      form = toForm(original.spec);
    }
  });

  const readonly = $derived(
    !!editing && (!!original?.project || !session.can("bot.update")),
  );
  const title = $derived(t(!editing ? "new_bot" : readonly ? "view_bot" : "edit_bot"));
  const otherTools = $derived(
    (original?.spec.tools ?? []).filter((tool) => !(TOOLS as readonly string[]).includes(tool)),
  );

  const wrong = $derived(
    form && !readonly
      ? // While it is saved, a new bot enters the list: its name is not taken.
        problems(form, { editing: !!editing, names: busy ? [] : bots.names, tried })
      : [],
  );
  const issues = $derived(countByTab(wrong));
  const why = (field: keyof Form) => wrong.find((p) => p.field === field)?.why;
  const nameError = $derived.by(() => {
    const problem = why("name");
    if (!problem || problem === "number") return undefined;
    return problem === "empty" ? t("name_hint") : t(`name_${problem}`);
  });
  const badNumber = (field: keyof Form) => (why(field) ? t("number_bad") : undefined);

  /** The panels stay in the page, hidden: nothing typed is lost. */
  async function select(next: TabId) {
    tab = next;
    await tick();
    // From far down a long tab, the next one is read from its top.
    const bar = element?.querySelector("[role=tablist]");
    const panel = element?.querySelector(`#panel-${next}`);
    if (bar && panel && panel.getBoundingClientRect().top < bar.getBoundingClientRect().bottom) {
      panel.scrollIntoView({ block: "start" });
    }
  }

  /** The first field to correct, in its tab. */
  async function showProblem() {
    tab = tabToFix(wrong, tab);
    await tick();
    const field = element
      ?.querySelector(`#panel-${tab}`)
      ?.querySelector<HTMLElement>('[aria-invalid="true"], [data-invalid] select');
    field?.focus({ preventScroll: true });
    field?.scrollIntoView({ block: "center" });
  }

  /** Models of one provider mean nothing to another. */
  function setProvider(name: string) {
    if (!form || !original || form.provider === name) return;
    const spec = original.spec;
    const back = name === spec.provider ? toForm(spec) : null;
    form.provider = name;
    form.model = back?.model ?? "";
    form.lightModel = back?.lightModel ?? "";
    form.judgeModel = back?.judgeModel ?? "";
    form.contextWindow = back?.contextWindow ?? "";
  }

  function setTool(tool: Tool, on: boolean) {
    if (!form) return;
    form.tools = on ? [...form.tools, tool] : form.tools.filter((x) => x !== tool);
  }

  /** `false`: given up, what was typed is kept. */
  async function update(spec: BotSpec, persona: string | undefined, read: BotDetails) {
    // Again if it changes once more while the question is open.
    for (let base = read; ; ) {
      try {
        await bots.update(spec, persona, base);
        return true;
      } catch (error) {
        const settings = conflicts(error);
        if (!settings) throw error;
        const names = settings.map((s) => (s === "reasoning" ? t("thinking") : t(s))).join(", ");
        const mine = await confirm({
          title: t("conflict_title"),
          message: t("conflict", { settings: names }),
          confirmLabel: t("conflict_mine"),
          danger: true,
        });
        if (!mine) return false;
        base = rebase(base, await bots.get(spec.name), settings);
      }
    }
  }

  async function save(event: SubmitEvent) {
    event.preventDefault();
    if (!form || !original || readonly || busy) return;
    tried = true;
    if (wrong.length) {
      toasts.show(t("fix"), "danger");
      void showProblem();
      return;
    }
    if (form.policy === "yolo" && !(editing && original.spec.policy === "yolo")) {
      const ok = await confirm({
        title: t("yolo_title"),
        message: t("yolo_warning"),
        confirmLabel: t("yolo_confirm"),
        danger: true,
      });
      if (!ok) return;
    }
    busy = true;
    const spec = toSpec(form, original.spec);
    try {
      if (editing) {
        // An untouched text is not sent: it may be shared with other bots.
        const changed = form.persona !== (original.persona_text ?? "");
        if (!(await update(spec, changed ? form.persona : undefined, original))) {
          busy = false;
          return;
        }
        toasts.show(t("saved"), "ok");
      } else {
        await bots.create({ ...spec, persona: spec.name }, form.persona);
        toasts.show(t("created", { name: spec.name }), "ok");
      }
      router.navigate("/bots");
    } catch (error) {
      showError(error);
      busy = false;
    }
  }
</script>

<Page {title} subtitle={editing} back="/bots" backOnDesktop>
  {#snippet actions()}
    {#if form && !readonly && !failure}
      <Button variant="primary" type="submit" form="bot" {busy}>
        {t(editing ? "save" : "create")}
      </Button>
    {/if}
  {/snippet}

  {#if failure}
    <EmptyState title={failure}>
      <a class="back" href="/bots" onclick={router.follow}>{t("back_to_list")}</a>
    </EmptyState>
  {:else if !form}
    <Loading />
  {:else}
    {#if original?.project}<Notice>{t("project_note")}</Notice>{/if}

    <form id="bot" novalidate onsubmit={save} bind:this={element}>
      <EditorTabs active={tab} {issues} onselect={select} />

      <div class="panel" role="tabpanel" id="panel-identity" aria-labelledby="tab-identity" hidden={tab !== "identity"}>
        <Card>
          <div class="stack">
            <div class="who">
              <BotFrame size="lg" bot={form.name.trim() || "?"} look={form.appearance}><Avatar bot={form.name.trim() || "?"} look={form.appearance} size={36} /></BotFrame>
              {#if editing}
                <h2>{editing}</h2>
              {:else}
                <Input
                  label={t("name")}
                  hint={t("name_hint")}
                  error={nameError}
                  bind:value={form.name}
                  maxlength={40}
                  autocomplete="off"
                  autocapitalize="off"
                  spellcheck={false}
                />
              {/if}
            </div>
            <Input
              label={t("role")}
              hint={t("role_hint")}
              placeholder={t("role_example")}
              bind:value={form.role}
              maxlength={40}
              disabled={readonly}
            />
            <Input
              label={t("persona")}
              hint={t("persona_hint")}
              placeholder={t("persona_example")}
              multiline
              rows={6}
              bind:value={form.persona}
              disabled={readonly}
            />
            {#if session.can("voice.status")}
              <VoiceChoice bind:value={form.voice} disabled={readonly} {voice} />
            {/if}
          </div>
        </Card>
        <AppearanceEditor name={form.name.trim() || editing || ""} bind:look={form.appearance} disabled={readonly} />
      </div>

      <div class="panel" role="tabpanel" id="panel-ai" aria-labelledby="tab-ai" hidden={tab !== "ai"}>
        <Card>
          <div class="stack">
            <h3>{t("brain")}</h3>
            <ModelPicker
              bind:provider={form.provider}
              bind:model={form.model}
              bind:models
              providerError={why("provider") && t("provider_missing")}
              error={why("model") && t("model_missing")}
              disabled={readonly}
              onprovider={setProvider}
            />
            <EffortSelect bind:value={form.reasoning} disabled={readonly} />
            <small class="muted">{t("effort_hint")}</small>
          </div>
        </Card>
      </div>

      <div class="panel" role="tabpanel" id="panel-rights" aria-labelledby="tab-rights" hidden={tab !== "rights"}>
        <Card>
          <fieldset class="tools" disabled={readonly}>
            <legend>{t("tools")}</legend>
            {#each TOOLS as tool (tool)}
              <Checkbox
                label={t(`tool_${tool}`)}
                bind:checked={() => form!.tools.includes(tool), (on) => setTool(tool, on)}
              />
            {/each}
            {#each otherTools as tool (tool)}
              <Checkbox label={tool} checked disabled />
            {/each}
          </fieldset>
        </Card>
        <Card>
          <McpChoice bind:chosen={form.mcp} disabled={readonly} />
        </Card>
      </div>

      <div class="panel" role="tabpanel" id="panel-caution" aria-labelledby="tab-caution" hidden={tab !== "caution"}>
        <Card>
          <PolicyPicker bind:value={form.policy} disabled={readonly} />
        </Card>
        <Card>
          <fieldset disabled={readonly}>
            <legend>{t("advanced")}</legend>
            <p class="muted">{t("advanced_hint")}</p>
            <Checkbox label={t("can_create_bots")} bind:checked={form.canCreateBots} />
            <datalist id="bot-models">
              {#each models as name (name)}<option value={name}></option>{/each}
            </datalist>
            <div class="fields">
              <Input
                label={t("light_model")}
                hint={t("same_provider")}
                list="bot-models"
                mono
                autocomplete="off"
                bind:value={form.lightModel}
              />
              <Input
                label={t("judge_model")}
                hint={t("judge_hint")}
                list="bot-models"
                mono
                autocomplete="off"
                bind:value={form.judgeModel}
              />
              <Input
                label={t("max_tokens")}
                inputmode="numeric"
                error={badNumber("maxTokens")}
                bind:value={form.maxTokens}
              />
              <Input
                label={t("context_window")}
                inputmode="numeric"
                error={badNumber("contextWindow")}
                bind:value={form.contextWindow}
              />
              <Input
                label={t("reflect_every")}
                hint={t("reflect_hint")}
                inputmode="numeric"
                error={badNumber("reflectEvery")}
                bind:value={form.reflectEvery}
              />
            </div>
          </fieldset>
        </Card>
      </div>
    </form>
  {/if}
</Page>

<style>
  .back {
    display: inline-flex;
    align-items: center;
    min-height: var(--touch-target);
  }
  form,
  .panel {
    display: flex;
    flex-direction: column;
    gap: var(--space-4);
    min-width: 0;
  }
  .panel {
    /* Below the tabs, which stay in view. */
    scroll-margin-top: 64px;
  }
  .panel[hidden] {
    display: none;
  }
  .who {
    display: flex;
    align-items: center;
    gap: var(--space-4);
    min-width: 0;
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
    font-size: var(--text-md);
    font-weight: 600;
  }
  h3 {
    font-size: var(--text-md);
    letter-spacing: normal;
  }
  .tools {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(var(--tile-md), 1fr));
    column-gap: var(--space-3);
  }
  .fields {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(var(--tile-md), 1fr));
    gap: var(--space-3);
    align-items: start;
    margin-top: var(--space-2);
  }
</style>
