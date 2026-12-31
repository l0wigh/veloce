<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import { prefs, VOICE_SILENCE, VOICE_THRESHOLD } from "../../lib/stores/prefs.svelte";
  import type { VoiceEngine } from "../../lib/proto/VoiceEngine";
  import type { VoicePackage } from "../../lib/proto/VoicePackage";
  import type { VoicePackageStatus } from "../../lib/proto/VoicePackageStatus";
  import type { VoiceSide } from "../../lib/proto/VoiceSide";
  import { Button, Card, Input, Notice, Section, showError } from "../../lib/ui";
  import type { Mic } from "../../lib/voice/ears";
  import { openMic } from "../../lib/voice/mic";
  import type { VoiceControl } from "../../lib/voice/types";
  import { loudness } from "../../lib/voice/wav";
  import Fold from "./Fold.svelte";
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

  /** Each in its own words; the sentence is how the server knows the language. */
  const LANGUAGES = [
    { package: "pocket", code: "fr", name: "Français", sample: "Bonjour, voici la voix que tu entendras pendant nos appels." },
    { package: "pocket_english", code: "en", name: "English", sample: "Hello, this is the voice you will hear during our calls." },
  ] as const;
  /** Those that listen, and the languages they hear. */
  const LISTENERS = [
    { package: "tinyasr", hears: ["fr", "en", "de", "es", "it", "pt"] },
    { package: "whisper", hears: null },
  ] as const;
  const hears = (codes: readonly string[] | null) => {
    if (!codes) return t("all_languages");
    const names = new Intl.DisplayNames([prefs.locale], { type: "language" });
    return codes.map((code) => names.of(code)).join(", ");
  };
  /** That of the interface first. */
  const languages = $derived(
    [...LANGUAGES].sort((a, b) => Number(b.code === prefs.locale) - Number(a.code === prefs.locale)),
  );
  const speaks = $derived(
    LANGUAGES.some((l) => status?.packages.some((p) => p.package === l.package && p.install.state === "installed")),
  );
  /** Unfolded from the start when a side is not that of this server. */
  let advanced = $state<boolean>();
  const elsewhere = $derived(!!status && SIDES.some((name) => status[name].engine !== "local"));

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

  function listenWith(id: VoicePackage) {
    void run(`use-${id}`, () => voice.set({ input: { ...status!.input, package: id } }));
  }

  function chooseVoice(name: string) {
    void run("voice", () => voice.set({ output: { ...status!.output, voice: name } }));
  }

  // Microphone settings of this device, and a short live test on a click only.
  const browserListens = $derived(status?.input.engine === "browser");
  const decimal = (value: number, digits: number) =>
    new Intl.NumberFormat(prefs.locale, { minimumFractionDigits: digits, maximumFractionDigits: digits }).format(value);
  const share = (value: number) =>
    Math.min(1, Math.max(0, (value - VOICE_THRESHOLD.min) / (VOICE_THRESHOLD.max - VOICE_THRESHOLD.min)));
  let mic = $state.raw<Mic | null>(null);
  let opening = $state(false);
  let micLevel = $state(0);
  let micRun = 0;

  async function toggleMic() {
    if (mic || opening) {
      stopMic();
      return;
    }
    const run = ++micRun;
    opening = true;
    micLevel = 0;
    try {
      const opened = await openMic((samples) => {
        if (run === micRun) micLevel = loudness(samples);
      });
      if (run !== micRun) {
        opened.stop();
        return;
      }
      mic = opened;
    } catch (e) {
      if (run === micRun) showError(e);
    } finally {
      if (run === micRun) opening = false;
    }
  }

  function stopMic() {
    micRun++;
    opening = false;
    micLevel = 0;
    mic?.stop();
    mic = null;
  }

  onMount(() => {
    const hidden = () => {
      if (document.visibilityState === "hidden") stopMic();
    };
    const leave = () => stopMic();
    document.addEventListener("visibilitychange", hidden);
    window.addEventListener("pagehide", leave);
    return () => {
      document.removeEventListener("visibilitychange", hidden);
      window.removeEventListener("pagehide", leave);
    };
  });
  onDestroy(stopMic);

  const megabytes = (bytes: number) =>
    `${new Intl.NumberFormat(prefs.locale).format(Math.round(bytes / 1e6))}\u00a0${t("mb")}`;
  const percent = (p: VoicePackageStatus, received: number) =>
    new Intl.NumberFormat(prefs.locale, { style: "percent" }).format(
      p.size ? Math.min(1, received / p.size) : 0,
    );
</script>

{#snippet row(p: VoicePackageStatus, code: string, title: string, note: string, sample?: string, listens = false)}
  {@const state = p.install.state}
  {@const used = listens && status?.input.engine === "local" && status.listens === p.package}
  <div class="item" data-package={p.package}>
    <span class="code" class:on={state === "installed"} aria-hidden="true">{code}</span>
    <div class="what">
      <strong>{title}</strong>
      <span class="muted">
        {#if state === "installed"}<span class="ok">{t(used ? "used" : "installed")}</span>{" · "}{:else if p.install.state === "installing"}{t("installing")}
          {percent(p, p.install.received)}{" · "}{/if}{megabytes(p.size)}{note && ` · ${note}`}
      </span>
      {#if state === "unsupported"}<span class="muted">{t("unsupported_here")}</span>{/if}
    </div>
    <div class="acts">
      {#if state === "installed"}
        {#if listens && !used && status?.input.engine === "local"}
          <Button
            small
            aria-label={t("of", { action: t("use"), name: title })}
            busy={busy === `use-${p.package}`}
            onclick={() => listenWith(p.package)}
          >
            {t("use")}
          </Button>
        {/if}
        {#if sample && status?.output.engine === "local"}
          <Button
            small
            aria-label={t("of", { action: t("play"), name: title })}
            busy={busy === `play-${p.package}`}
            onclick={() => run(`play-${p.package}`, () => voice.sample(sample))}
          >
            {t("play")}
          </Button>
        {/if}
        <Button
          small
          aria-label={t("of", { action: t("remove"), name: title })}
          busy={busy === p.package}
          onclick={() => run(p.package, () => voice.remove(p.package))}
        >
          {t("remove")}
        </Button>
      {:else if state === "installing"}
        <Button
          small
          aria-label={t("of", { action: t("cancel"), name: title })}
          busy={busy === p.package}
          onclick={() => run(p.package, () => voice.remove(p.package))}
        >
          {t("cancel")}
        </Button>
      {:else if state !== "unsupported"}
        {@const action = t(state === "failed" ? "retry" : "install")}
        <Button
          small
          variant="primary"
          aria-label={t("of", { action, name: title })}
          busy={busy === p.package}
          onclick={() => run(p.package, () => voice.install(p.package))}
        >
          {action}
        </Button>
      {/if}
    </div>
    {#if p.install.state === "installing"}
      <progress max={p.size} value={p.install.received} aria-label={title}></progress>
    {:else if p.install.state === "failed"}
      <div class="wide"><Notice tone="danger" role="alert">{p.install.message}</Notice></div>
    {/if}
  </div>
{/snippet}

{#if voice.failed}
  <Notice tone="danger" role="alert">
    {voice.failed}
    {#snippet action()}<Button small onclick={() => voice.load()}>{t("retry")}</Button>{/snippet}
  </Notice>
{/if}

{#if !status}
  {#if !voice.failed}<p class="muted">{t("loading")}</p>{/if}
{:else}
  <Section title={t("languages")}>
    <p class="muted">{t("languages_help")}</p>
    {#if status.output.engine !== "local"}<p class="muted">{t("languages_unused")}</p>{/if}
    <Card class="rows">
      {#each languages as l (l.package)}
        {@const p = status.packages.find((p) => p.package === l.package)}
        {#if p}{@render row(p, l.code.toUpperCase(), l.name, l.code === prefs.locale ? t("interface_language") : "", l.sample)}{/if}
      {/each}
    </Card>
  </Section>

  <Section title={t("general_voice")}>
    <Card>
      <div class="stack">
        {#if status.output.engine === "local" && !speaks}
          <p class="muted">{t("no_language")}</p>
        {:else}
          {#if status.output.engine === "local"}
            <label class="field">
              <span>{t("voice_name")}</span>
              <select
                name="output-voice"
                value={status.output.voice ?? status.voices[0] ?? ""}
                disabled={busy === "voice"}
                onchange={(e) => chooseVoice(e.currentTarget.value)}
              >
                {#each status.voices as v (v)}
                  <option value={v}>{v}</option>
                {/each}
              </select>
            </label>
            <p class="muted">{t("general_voice_help")}</p>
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

  <Section title={t("understanding")}>
    <p class="muted">{t("understanding_help")}</p>
    {#if status.input.engine !== "local"}<p class="muted">{t("understanding_unused")}</p>{/if}
    <Card class="rows">
      {#each LISTENERS as l (l.package)}
        {@const p = status.packages.find((p) => p.package === l.package)}
        {#if p}{@render row(p, "Aa", p.name, hears(l.hears), undefined, true)}{/if}
      {/each}
    </Card>
  </Section>

  <Section title={t("micro")}>
    <Card>
      <div class="stack micro">
        {#if browserListens}
          <p class="muted">{t("mic_browser")}</p>
        {:else}
          <p class="muted">{t("mic_device")}</p>
          <label class="field">
            <span>{t("mic_threshold")}</span>
            <input
              type="range"
              name="voice-threshold"
              min={VOICE_THRESHOLD.min}
              max={VOICE_THRESHOLD.max}
              step="0.001"
              value={prefs.voiceThreshold}
              aria-valuetext={decimal(prefs.voiceThreshold, 3)}
              oninput={(e) => (prefs.voiceThreshold = Number(e.currentTarget.value))}
            />
            <output class="muted">{decimal(prefs.voiceThreshold, 3)}</output>
          </label>
          <label class="field">
            <span>{t("mic_silence")}</span>
            <input
              type="range"
              name="voice-silence"
              min={VOICE_SILENCE.min}
              max={VOICE_SILENCE.max}
              step="100"
              value={prefs.voiceSilence}
              aria-valuetext={t("mic_seconds", { value: decimal(prefs.voiceSilence / 1000, 1) })}
              oninput={(e) => (prefs.voiceSilence = Number(e.currentTarget.value))}
            />
            <output class="muted">{t("mic_seconds", { value: decimal(prefs.voiceSilence / 1000, 1) })}</output>
          </label>
        {/if}
        <div class="mic-test">
          <Button onclick={toggleMic} aria-pressed={!!mic || opening}>
            {mic || opening ? t("mic_stop") : t("mic_test")}
          </Button>
          <div
            class="mic-meter"
            role="meter"
            aria-label={t("mic_level")}
            aria-valuemin={VOICE_THRESHOLD.min}
            aria-valuemax={VOICE_THRESHOLD.max}
            aria-valuenow={Number(Math.min(VOICE_THRESHOLD.max, Math.max(VOICE_THRESHOLD.min, micLevel)).toFixed(3))}
          >
            <span class="mic-fill" style="width: {share(micLevel) * 100}%" data-mic-level></span>
            <span class="mic-mark" style="left: {share(prefs.voiceThreshold) * 100}%" data-mic-threshold></span>
          </div>
        </div>
      </div>
    </Card>
  </Section>

  <Fold title={t("advanced")} bind:open={() => advanced ?? elsewhere, (open) => (advanced = open)}>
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
          </div>
        </Card>
      </Section>
    {/each}
  </Fold>

  <p class="muted credit">{t("credit")}</p>
{/if}

<style>
  /* The rows touch the edges of their card. */
  :global(.card.rows) {
    padding: 0;
  }
  .item {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2) var(--space-3);
    padding: var(--space-3) var(--space-4);
  }
  .item + .item {
    border-top: 1px solid var(--border);
  }
  .code {
    flex: none;
    display: grid;
    place-items: center;
    width: 34px;
    height: 34px;
    border-radius: var(--radius-sm);
    background: var(--surface-hover);
    color: var(--text-2);
    font-size: var(--text-xs);
    font-weight: 650;
  }
  .code.on {
    background: var(--accent-soft);
    color: var(--accent-text);
  }
  .what {
    flex: 1 1 150px;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }
  .what .muted {
    font-size: var(--text-xs);
  }
  .acts {
    display: flex;
    gap: var(--space-2);
    margin-left: auto;
  }
  .wide {
    flex-basis: 100%;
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
  .field input[type="range"] {
    width: 100%;
    min-height: var(--touch);
    margin: 0;
    accent-color: var(--accent);
  }
  output {
    font-size: var(--text-xs);
    font-variant-numeric: tabular-nums;
  }
  .mic-test {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-3);
  }
  .mic-meter {
    position: relative;
    flex: 1 1 150px;
    min-width: 0;
    height: 14px;
    border: 1px solid var(--border);
    border-radius: var(--radius-pill);
    background: var(--canvas);
  }
  .mic-fill {
    position: absolute;
    top: 0;
    bottom: 0;
    left: 0;
    border-radius: inherit;
    background: var(--accent);
    opacity: 0.7;
  }
  .mic-mark {
    position: absolute;
    top: -2px;
    bottom: -2px;
    width: 2px;
    background: var(--text-1);
    transform: translateX(-1px);
  }
</style>
