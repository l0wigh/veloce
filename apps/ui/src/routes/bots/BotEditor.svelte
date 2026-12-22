<script lang="ts">
  import type { BotDetails } from "../../lib/proto/BotDetails";
  import { router } from "../../lib/router/router.svelte";
  import { bots, session } from "../../lib/stores";
  import {
    Avatar, BotFrame, Button, Card, Checkbox, confirm, EffortSelect, EmptyState, errorText, Input, Loading, Notice, Page, showError, toasts,
  } from "../../lib/ui";
  import {
    blankSpec, isCount, nameProblem, TOOLS, toForm, toSpec, type Form, type Tool,
  } from "./form";
  import { t } from "./messages";
  import AppearanceEditor from "./AppearanceEditor.svelte";
  import McpChoice from "./McpChoice.svelte";
  import ModelPicker from "./ModelPicker.svelte";
  import PolicyPicker from "./PolicyPicker.svelte";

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
  let advanced = $state(false);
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

  const problem = $derived(form && !editing ? nameProblem(form.name, bots.names) : null);
  const nameError = $derived.by(() => {
    if (!problem || (problem === "empty" && !tried)) return undefined;
    return problem === "empty" ? t("name_hint") : t(`name_${problem}`);
  });
  const modelError = $derived(tried && form && !form.model.trim() ? t("model_missing") : undefined);
  const badNumber = (value: string, min = 1) => (isCount(value, min) ? undefined : t("number_bad"));
  const numbersOk = $derived(
    !!form &&
      isCount(form.maxTokens) &&
      isCount(form.contextWindow) &&
      isCount(form.reflectEvery, 0),
  );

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

  async function save(event: SubmitEvent) {
    event.preventDefault();
    if (!form || !original || readonly || busy) return;
    tried = true;
    if (!numbersOk) advanced = true;
    if (problem || !form.model.trim() || !form.provider || !numbersOk) {
      toasts.show(t("fix"), "danger");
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
        await bots.update(spec, changed ? form.persona : undefined);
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

<Page {title} back="/bots">
  {#if failure}
    <EmptyState title={failure}>
      <a class="back" href="/bots" onclick={router.follow}>{t("back_to_list")}</a>
    </EmptyState>
  {:else if !form}
    <Loading />
  {:else}
    <form id="bot" class="stack" novalidate onsubmit={save}>
      {#if original?.project}<Notice>{t("project_note")}</Notice>{/if}

      <Card>
        <div class="stack">
          <div class="who">
            <BotFrame size="lg" bot={form.name.trim() || "?"} look={form.appearance}><Avatar bot={form.name.trim() || "?"} look={form.appearance} size={28} /></BotFrame>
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
        </div>
      </Card>

      <AppearanceEditor name={form.name.trim() || editing || ""} bind:look={form.appearance} disabled={readonly} />

      <Card>
        <div class="stack">
          <h3>{t("brain")}</h3>
          <ModelPicker
            bind:provider={form.provider}
            bind:model={form.model}
            bind:models
            error={modelError}
            disabled={readonly}
            onprovider={setProvider}
          />
          <EffortSelect bind:value={form.reasoning} disabled={readonly} />
          <small class="muted">{t("effort_hint")}</small>
        </div>
      </Card>

      <Card>
        <Input
          label={t("persona")}
          hint={t("persona_hint")}
          placeholder={t("persona_example")}
          multiline
          rows={6}
          bind:value={form.persona}
          disabled={readonly}
        />
      </Card>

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

      <Card>
        <PolicyPicker bind:value={form.policy} disabled={readonly} />
      </Card>

      <Card>
        <details bind:open={advanced}>
          <summary>{t("advanced")}</summary>
          <fieldset class="stack" disabled={readonly}>
            <p class="muted">{t("advanced_hint")}</p>
            <Checkbox label={t("can_create_bots")} bind:checked={form.canCreateBots} />
            <datalist id="bot-models">
              {#each models as name (name)}<option value={name}></option>{/each}
            </datalist>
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
              error={badNumber(form.maxTokens)}
              bind:value={form.maxTokens}
            />
            <Input
              label={t("context_window")}
              inputmode="numeric"
              error={badNumber(form.contextWindow)}
              bind:value={form.contextWindow}
            />
            <Input
              label={t("reflect_every")}
              hint={t("reflect_hint")}
              inputmode="numeric"
              error={badNumber(form.reflectEvery, 0)}
              bind:value={form.reflectEvery}
            />
          </fieldset>
        </details>
      </Card>
    </form>
  {/if}

  {#snippet footer()}
    {#if form && !readonly && !failure}
      <Button variant="primary" type="submit" form="bot" block {busy}>
        {t(editing ? "save" : "create")}
      </Button>
    {/if}
  {/snippet}
</Page>

<style>
  .back {
    display: inline-flex;
    align-items: center;
    min-height: var(--touch-target);
  }
  form {
    gap: var(--space-4);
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
    font-size: var(--text-sm);
    font-weight: 600;
  }
  .tools {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(var(--tile-md), 1fr));
    column-gap: var(--space-3);
  }
  summary {
    min-height: var(--touch);
    align-content: center;
    font-weight: 600;
    cursor: pointer;
  }
</style>
