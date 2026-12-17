<script lang="ts">
  import { packs } from "../../lib/avatar/registry";
  import { router } from "../../lib/router/router.svelte";
  import { prefs, session } from "../../lib/stores";
  import type { Locale, Theme } from "../../lib/stores/prefs.svelte";
  import { Avatar, Button, Card, Checkbox, Icon, Page, Select, showError } from "../../lib/ui";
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
  <section class="stack">
    <h2>{t("appearance")}</h2>
    <Card>
      <div class="stack">
        <Select label={t("language")} options={locales} bind:value={prefs.locale} />
        <Select label={t("theme")} options={themes} bind:value={prefs.theme} />
        <Select label={t("avatars")} options={avatars} bind:value={prefs.avatarPack} />
        <Checkbox label={t("no_motion")} hint={t("no_motion_hint")} bind:checked={prefs.noMotion} />
        <div class="row">
          {#each ["atlas", "coder", "reviewer", "ops"] as bot (bot)}
            <Avatar {bot} size={36} />
          {/each}
        </div>
      </div>
    </Card>
  </section>

  <a class="devices" href="/settings/devices" onclick={router.follow}>
    <Icon name="phone" size={22} />
    <span>
      <strong>{t("devices")}</strong>
      <span class="muted">{t("devices_help")}</span>
    </span>
    <Icon name="chevron" />
  </a>

  <Notifications />

  <Providers />
  <Usage />
  <Spending />

  <section class="stack">
    <h2>{t("install")}</h2>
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
  </section>

  {#if session.info}
    <p class="muted">{t("version")} {session.info.version}</p>
  {/if}
</Page>

<style>
  .devices {
    display: flex;
    align-items: center;
    gap: var(--v-space-3);
    padding: var(--v-space-4);
    border: 1px solid var(--v-border);
    border-radius: var(--v-radius-md);
    background: var(--v-glass);
    color: var(--v-ink);
    text-decoration: none;
  }
  .devices > span {
    display: flex;
    flex: 1;
    flex-direction: column;
  }
  ul {
    margin: 0;
    padding-left: var(--v-space-5);
  }
</style>
