<script lang="ts">
  import { packs } from "../../lib/avatar/registry";
  import { router } from "../../lib/router/router.svelte";
  import { prefs, session } from "../../lib/stores";
  import type { Locale, Theme } from "../../lib/stores/prefs.svelte";
  import {
    Avatar, BotFrame, Button, Card, Checkbox, Icon, ListRow, Page, Section, Select, showError,
  } from "../../lib/ui";
  import { install } from "./install.svelte";
  import { t } from "./messages";
  import Notifications from "./Notifications.svelte";
  import Providers from "./Providers.svelte";
  import Spending from "./Spending.svelte";
  import Usage from "./Usage.svelte";

  // Each language under its own name.
  const locales: { value: Locale; label: string }[] = [
    { value: "en", label: "English" },
    { value: "fr", label: "Français" },
  ];
  const themes = $derived(
    (["nocturne", "daylight", "system"] as Theme[]).map((v) => ({ value: v, label: t(`theme_${v}`) })),
  );
  const avatars = Object.entries(packs).map(([value, pack]) => ({ value, label: pack.label }));
</script>

<Page title={t("title")}>
  <Section title={t("appearance")}>
    <Card>
      <div class="stack">
        <Select label={t("language")} options={locales} bind:value={prefs.locale} />
        <Select label={t("theme")} options={themes} bind:value={prefs.theme} />
        <Select label={t("avatars")} options={avatars} bind:value={prefs.avatarPack} />
        <Checkbox label={t("no_motion")} hint={t("no_motion_hint")} bind:checked={prefs.noMotion} />
        <div class="row">
          {#each ["atlas", "coder", "reviewer", "ops"] as bot (bot)}
            <BotFrame size="lg"><Avatar {bot} size={28} /></BotFrame>
          {/each}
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
</Page>

<style>
  .links {
    margin: 0;
    padding: 0;
    list-style: none;
  }
  ul:not(.links) {
    margin: 0;
    padding-left: var(--space-5);
  }
</style>
