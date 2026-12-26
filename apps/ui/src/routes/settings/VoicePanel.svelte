<script lang="ts">
  import { onMount } from "svelte";
  import { prefs } from "../../lib/stores/prefs.svelte";
  import type { VoiceEngine } from "../../lib/proto/VoiceEngine";
  import type { VoicePackageStatus } from "../../lib/proto/VoicePackageStatus";
  import type { VoiceSide } from "../../lib/proto/VoiceSide";
  import { Button, Card, Input, Notice, Section, showError } from "../../lib/ui";
  import type { VoiceControl } from "../../lib/voice/types";
  import { t } from "./voiceMessages";

  // The voice of the server: what is installed, what listens, what speaks.
  let { voice }: { voice: VoiceControl } = $props();

  onMount(() => void voice.load());

  const status = $derived(voice.status);
  const SIDES = ["input", "output"] as const;
  type SideName = (typeof SIDES)[number];
  const engines = $derived(
    (["local", "openai", "browser"] as const).map((value) => ({ value, label: t(`engine_${value}`) })),
  );

  /** The other server being filled in, kept here until it can work. */
  type Draft = { url: string; api_key_env: string; model: string };
  let drafts = $state<Partial<Record<SideName, Draft>>>({});

  let busy = $state("");
  async function run(what: string, work: () => Promise<void>) {
    busy = what;
    try {
      await work();
    } catch (e) {
      showError(e);
    } finally {
      busy = "";
    }
  }

  const blank = (side: VoiceSide): Draft => ({
    url: side.url ?? "",
    api_key_env: side.api_key_env ?? "",
    model: side.model ?? "",
  });

  function edit(name: SideName, draft: Draft) {
    drafts[name] = draft;
  }

  function choose(name: SideName, engine: VoiceEngine) {
    const side = status![name];
    if (engine === "openai" && !side.url) {
      drafts[name] = blank(side);
      return;
    }
    delete drafts[name];
    void run(name, () => voice.set({ [name]: { ...side, engine } }));
  }

  function save(name: SideName, draft: Draft) {
    const side: VoiceSide = { ...status![name], engine: "openai", url: draft.url.trim() };
    side.api_key_env = draft.api_key_env.trim() || undefined;
    side.model = draft.model.trim() || undefined;
    // Another server has its own voices.
    if (status![name].engine !== "openai") delete side.voice;
    void run(name, async () => {
      await voice.set({ [name]: side });
      // The form goes once the server says it uses what was typed.
      if (voice.status?.[name].engine === "openai") delete drafts[name];
    });
  }

  function chooseVoice(name: string) {
    void run("voice", () => voice.set({ output: { ...status!.output, voice: name } }));
  }

  const megabytes = (bytes: number) =>
    `${new Intl.NumberFormat(prefs.locale).format(Math.round(bytes / 1e6))}\u00a0${t("mb")}`;
  const percent = (p: VoicePackageStatus, received: number) =>
    new Intl.NumberFormat(prefs.locale, { style: "percent" }).format(
      p.size ? Math.min(1, received / p.size) : 0,
    );
</script>

{#if voice.failed}
  <Notice tone="danger" role="alert">
    {voice.failed}
    {#snippet action()}<Button small onclick={() => voice.load()}>{t("retry")}</Button>{/snippet}
  </Notice>
{/if}

{#if !status}
  {#if !voice.failed}<p class="muted">{t("loading")}</p>{/if}
{:else}
  <Section title={t("engines")}>
    <p class="muted">{t("engines_help")}</p>
    {#each status.packages as p (p.package)}
      <Card data-package={p.package}>
        <div class="stack">
          <div class="head">
            <strong>{p.name}</strong>
            <span class="muted">{t(`role_${p.package}`)} · {megabytes(p.size)}</span>
          </div>
          {#if p.install.state === "installed"}
            <div class="row">
              <span class="ok">{t("installed")}</span>
              <Button small busy={busy === p.package} onclick={() => run(p.package, () => voice.remove(p.package))}>
                {t("remove")}
              </Button>
            </div>
          {:else if p.install.state === "installing"}
            <progress max={p.size} value={p.install.received} aria-label={p.name}></progress>
            <span class="muted">{t("installing")} {percent(p, p.install.received)}</span>
          {:else if p.install.state === "unsupported"}
            <span class="muted">{t("unsupported_here")}</span>
          {:else}
            {#if p.install.state === "failed"}
              <Notice tone="danger" role="alert">{p.install.message}</Notice>
            {/if}
            <div class="row">
              {#if p.install.state === "absent"}<span class="muted">{t("absent")}</span>{/if}
              <Button small busy={busy === p.package} onclick={() => run(p.package, () => voice.install(p.package))}>
                {p.install.state === "failed" ? t("retry") : t("install")}
              </Button>
            </div>
          {/if}
        </div>
      </Card>
    {/each}
  </Section>

  {#each SIDES as name (name)}
    {@const side = status[name]}
    {@const draft = drafts[name] ?? (side.engine === "openai" ? blank(side) : undefined)}
    <Section title={t(`side_${name}`)}>
      <Card>
        <div class="stack">
          <label class="field">
            <span>{t("engine")}</span>
            <select
              name="{name}-engine"
              value={drafts[name] ? "openai" : side.engine}
              disabled={busy === name}
              onchange={(e) => choose(name, e.currentTarget.value as VoiceEngine)}
            >
              {#each engines as option (option.value)}
                <option value={option.value}>{option.label}</option>
              {/each}
            </select>
          </label>

          {#if draft}
            {#if name === "input"}<p class="muted">{t("leaves_input")}</p>{:else}<p class="muted">{t("leaves_output")}</p>{/if}
            <form
              class="stack"
              onsubmit={(e) => {
                e.preventDefault();
                save(name, draft);
              }}
            >
              <Input
                name="{name}-url"
                type="url"
                label={t("url")}
                value={draft.url}
                oninput={(e) => edit(name, { ...draft, url: e.currentTarget.value })}
                required
              />
              <Input
                name="{name}-api-key-env"
                label={t("key_env")}
                hint={t("key_env_help")}
                value={draft.api_key_env}
                oninput={(e) => edit(name, { ...draft, api_key_env: e.currentTarget.value })}
                autocomplete="off"
                mono
              />
              <Input
                name="{name}-model"
                label={t("model")}
                value={draft.model}
                oninput={(e) => edit(name, { ...draft, model: e.currentTarget.value })}
              />
              <div>
                <Button type="submit" variant="primary" busy={busy === name} disabled={!draft.url.trim()}>
                  {t("save")}
                </Button>
              </div>
            </form>
          {:else if side.engine === "browser"}
            <p class="muted">{t("browser_help")}</p>
          {/if}

          {#if name === "output"}
            {#if side.engine === "local" && !drafts.output}
              <label class="field">
                <span>{t("voice_name")}</span>
                <select
                  name="output-voice"
                  value={side.voice ?? status.voices[0] ?? ""}
                  disabled={busy === "voice"}
                  onchange={(e) => chooseVoice(e.currentTarget.value)}
                >
                  {#each status.voices as v (v)}
                    <option value={v}>{v}</option>
                  {/each}
                </select>
              </label>
            {/if}
            <div>
              <Button busy={busy === "sample"} onclick={() => run("sample", () => voice.sample(t("sample")))}>
                {t("listen")}
              </Button>
            </div>
          {/if}
        </div>
      </Card>
    </Section>
  {/each}

  <p class="muted credit">{t("credit")}</p>
{/if}

<style>
  .head {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    justify-content: space-between;
    gap: var(--space-2);
  }
  .row {
    justify-content: space-between;
  }
  .ok {
    color: var(--success-text);
  }
  progress {
    width: 100%;
    accent-color: var(--accent);
  }
  .field {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
  }
  .field span {
    color: var(--text-2);
    font-size: var(--text-xs);
    font-weight: 500;
  }
  select {
    min-height: var(--touch);
    padding: 0 var(--space-3);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--canvas);
    color: var(--text-1);
    font-size: var(--text-field);
  }
  .credit {
    font-size: var(--text-xs);
  }
</style>
