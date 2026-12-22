<script lang="ts">
  import { router } from "../../lib/router/router.svelte";
  import { prefs, session, updates } from "../../lib/stores";
  import type { Locale, Theme } from "../../lib/stores/prefs.svelte";
  import {
    Avatar, BotFrame, Button, Card, Checkbox, Icon, ListRow, Logo, Page, Section, Select, showError,
  } from "../../lib/ui";
  import { install } from "./install.svelte";
  import { t } from "./messages";
  import CronJobs from "./CronJobs.svelte";
  import McpServers from "./McpServers.svelte";
  import Notifications from "./Notifications.svelte";
  import Providers from "./Providers.svelte";
  import Spending from "./Spending.svelte";
  import Usage from "./Usage.svelte";

  // Each language under its own name.
  const locales: { value: Locale; label: string }[] = [
    { value: "en", label: "English" },
    { value: "fr", label: "Français" },
  ];
  let looking = $state(false);
  let verdict = $state("");
  async function look() {
    looking = true;
    verdict = "";
    try {
      const s = await updates.check();
      verdict = s.offered
        ? t("update_found", { version: s.offered })
        : t("update_current", { version: s.current });
    } catch (e) {
      showError(e);
    } finally {
      looking = false;
    }
  }
  const themes = $derived(
    (["nocturne", "daylight", "system"] as Theme[]).map((v) => ({ value: v, label: t(`theme_${v}`) })),
  );
</script>

<Page title={t("title")}>
  <Section title={t("appearance")}>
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
  </Section>

  <ul class="links">
    <ListRow href="/settings/devices">
      {#snippet leading()}<Icon name="phone" size={22} />{/snippet}
      <strong>{t("devices")}</strong>
      <span class="muted">{t("devices_help")}</span>
      {#snippet trailing()}<Icon name="chevron" />{/snippet}
    </ListRow>
  </ul>

  <Notifications />

  <Providers />
  <McpServers />
  <CronJobs />
  <Usage />
  <Spending />

  <Section title={t("install")}>
    <Card>
      <div class="stack">
        {#if install.done}
          <p>{t("install_done")}</p>
        {:else}
          <p>{t("install_help")}</p>
          {#if install.offer}
            <div>
              <Button variant="primary" onclick={() => install.prompt().catch(showError)}>
                {t("install_now")}
              </Button>
            </div>
          {/if}
          <ul>
            <li>{t("install_android")}</li>
            <li>{t("install_ios")}</li>
            <li>{t("install_desktop")}</li>
          </ul>
          <p class="muted">{t("install_https")}</p>
        {/if}
      </div>
    </Card>
  </Section>

  {#if session.info}
    <p class="muted">{t("version")} {session.info.version}</p>
  {/if}
  {#if session.can("update.check")}
    <div class="check">
      <Button small busy={looking} onclick={look}>{t("update_check")}</Button>
      {#if verdict}<span class="muted" role="status">{verdict}</span>{/if}
    </div>
  {/if}
</Page>

<style>
  .check {
    display: flex;
    align-items: center;
    gap: var(--space-3);
  }
  .links {
    margin: 0;
    padding: 0;
    list-style: none;
  }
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
  ul:not(.links) {
    margin: 0;
    padding-left: var(--space-5);
  }
</style>
