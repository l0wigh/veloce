<script lang="ts">
  // The first screen: language and theme, what bots can do, then start or resume.
  import { prefs } from "../../lib/stores";
  import type { Locale, Theme } from "../../lib/stores/prefs.svelte";
  import { Button, Logo } from "../../lib/ui";
  import { t } from "./bot/messages";
  import { flow, reachable } from "./flow.svelte";
  import { focused } from "./focus";
  import { t as shared } from "./messages";
  import { net } from "./net.svelte";

  const LOCALES: { value: Locale; label: string; name: string }[] = [
    { value: "fr", label: "FR", name: "Français" },
    { value: "en", label: "EN", name: "English" },
  ];
  const THEMES: Theme[] = ["nocturne", "daylight", "system"];

  /** The step to go back to; `null` when there is nothing to resume. */
  const resume = $derived.by(() => {
    const { status, step, provider } = flow.saved;
    if (status !== "started" && status !== "left") return null;
    // Left before choosing anything: that is a start.
    if (status === "left" && step === "choose" && !provider) return null;
    const found = reachable(step, flow.saved);
    return found === "welcome" ? null : found;
  });
</script>

<div class="welcome">
  <div class="card">
    <div class="prefs">
      <div class="seg" role="group" aria-label={t("language")}>
        {#each LOCALES as l (l.value)}
          <Button
            variant={prefs.locale === l.value ? "selected" : "standard"}
            aria-pressed={prefs.locale === l.value}
            aria-label={l.name}
            onclick={() => (prefs.locale = l.value)}>{l.label}</Button
          >
        {/each}
      </div>
      <div class="seg" role="group" aria-label={t("theme")}>
        {#each THEMES as theme (theme)}
          <Button
            variant={prefs.theme === theme ? "selected" : "standard"}
            aria-pressed={prefs.theme === theme}
            onclick={() => (prefs.theme = theme)}>{t(`theme_${theme}`)}</Button
          >
        {/each}
      </div>
    </div>

    <div class="brand"><Logo size={38} /><span>veloce</span></div>
    <div class="head">
      <h1 tabindex="-1" {@attach focused}>{t(resume ? "resume_title" : "welcome_title")}</h1>
      <p class="muted">{t(resume ? "resume_lead" : "welcome_lead")}</p>
    </div>
    <p class="safety">{t("safety")}</p>

    <div class="actions">
      <Button variant="primary" block disabled={!net.ok} onclick={() => flow.go(resume ?? "choose")}>
        {resume ? t("resume", { step: shared(`step_${resume}`) }) : t("start")}
      </Button>
      {#if resume}
        <Button block disabled={!net.ok} onclick={() => flow.restart()}>{t("restart")}</Button>
      {/if}
      <Button block onclick={() => flow.leave()}>{shared("later")}</Button>
    </div>
  </div>
</div>

<style>
  .welcome {
    display: flex;
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding: 24px 16px max(24px, env(safe-area-inset-bottom, 0px));
  }
  .card {
    display: flex;
    flex-direction: column;
    gap: 20px;
    width: 100%;
    max-width: 480px;
    /* Centered, and still scrollable from the top when too tall. */
    margin: auto;
  }
  .prefs {
    display: flex;
    flex-wrap: wrap;
    justify-content: space-between;
    gap: var(--space-3);
  }
  .seg {
    display: flex;
    gap: var(--space-1);
  }
  .brand {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    font-size: 26px;
    font-weight: 600;
  }
  .head {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }
  h1 {
    font-size: 24px;
    line-height: 1.25;
    outline: none;
  }
  .safety {
    padding: var(--space-3) var(--space-4);
    border: var(--hairline) solid var(--success-border);
    border-radius: var(--radius-sm);
    background: var(--success-soft);
    color: var(--success-text);
  }
  .actions {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }
</style>
