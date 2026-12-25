<script lang="ts">
  import { prefs } from "../../lib/stores";
  import type { Locale, Theme } from "../../lib/stores/prefs.svelte";
  import { Avatar, BotFrame, Card, Checkbox, Logo, Select } from "../../lib/ui";
  import SettingsPage from "./SettingsPage.svelte";
  import { t } from "./messages";

  // Each language under its own name.
  const locales: { value: Locale; label: string }[] = [
    { value: "en", label: "English" },
    { value: "fr", label: "Français" },
  ];
  const themes = $derived(
    (["nocturne", "daylight", "system"] as Theme[]).map((v) => ({ value: v, label: t(`theme_${v}`) })),
  );
</script>

<SettingsPage title={t("appearance")}>
  <Card>
    <div class="stack">
      <Select label={t("language")} options={locales} bind:value={prefs.locale} />
      <Select label={t("theme")} options={themes} bind:value={prefs.theme} />
      <Checkbox label={t("no_motion")} hint={t("no_motion_hint")} bind:checked={prefs.noMotion} />
      <div class="row">
        {#each ["atlas", "coder", "reviewer", "ops"] as bot (bot)}
          <BotFrame size="lg" {bot}><Avatar {bot} size={28} /></BotFrame>
        {/each}
      </div>
      <div class="previews">
        <div class="tile dark"><Logo size={24} theme="dark" /><span>veloce</span></div>
        <div class="tile light"><Logo size={24} theme="light" /><span>veloce</span></div>
        <div class="pwa">
          <span class="app-icon"><Logo size={28} theme="dark" /></span>
          <span>{t("pwa_icon")}</span>
        </div>
      </div>
    </div>
  </Card>
</SettingsPage>

<style>
  .previews {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 10px;
    padding-top: 6px;
    border-top: 1px solid var(--border);
  }
  .tile {
    display: inline-flex;
    align-items: center;
    gap: 9px;
    padding: 10px 14px;
    border: 1px solid;
    border-radius: 10px;
    font-size: var(--text-md);
    font-weight: 700;
    letter-spacing: -0.02em;
  }
  .tile.dark {
    border-color: var(--tile-dark-line);
    background: var(--tile-dark-bg);
    color: var(--tile-dark-text);
  }
  .tile.light {
    border-color: var(--tile-light-line);
    background: var(--tile-light-bg);
    color: var(--tile-light-text);
  }
  .pwa {
    display: inline-flex;
    align-items: center;
    gap: 10px;
    color: var(--text-2);
    font-size: var(--text-xs);
  }
  .app-icon {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 44px;
    height: 44px;
    border: 1px solid var(--tile-dark-line);
    border-radius: 12px;
    background: var(--tile-dark-bg);
  }
</style>
