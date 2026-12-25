<script lang="ts">
  import { session, updates } from "../../lib/stores";
  import { Button, Card, Section, showError } from "../../lib/ui";
  import { install } from "./install.svelte";
  import SettingsPage from "./SettingsPage.svelte";
  import { t } from "./messages";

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
</script>

<SettingsPage title={t("application")}>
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
</SettingsPage>

<style>
  .check {
    display: flex;
    align-items: center;
    gap: var(--space-3);
  }
  ul {
    margin: 0;
    padding-left: var(--space-5);
  }
</style>
