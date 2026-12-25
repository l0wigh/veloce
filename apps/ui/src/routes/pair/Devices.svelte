<script lang="ts">
  import type { Device } from "../../lib/proto/Device";
  import { formatTime } from "../../lib/i18n";
  import { client, session } from "../../lib/stores";
  import Button from "../../lib/ui/Button.svelte";
  import Card from "../../lib/ui/Card.svelte";
  import Chip from "../../lib/ui/Chip.svelte";
  import Input from "../../lib/ui/Input.svelte";
  import Notice from "../../lib/ui/Notice.svelte";
  import Section from "../../lib/ui/Section.svelte";
  import Spinner from "../../lib/ui/Spinner.svelte";
  import { confirm } from "../../lib/ui/confirm.svelte";
  import { errorText, showError } from "../../lib/ui/toast.svelte";
  import Notifications from "../settings/Notifications.svelte";
  import SettingsPage from "../settings/SettingsPage.svelte";
  import AddDevice from "./AddDevice.svelte";
  import { DeviceList } from "./devices.svelte";
  import InstallHint from "./InstallHint.svelte";
  import { t } from "./messages";

  const devices = new DeviceList(client);
  $effect(() => devices.watch());

  let adding = $state(false);
  let editing = $state<number | null>(null);
  let name = $state("");
  let busy = $state(false);

  async function run(action: () => Promise<unknown>) {
    busy = true;
    try {
      await action();
    } catch (e) {
      showError(e);
      void devices.load();
    } finally {
      busy = false;
    }
  }

  async function revoke(device: Device) {
    const ok = await confirm({
      title: t("revoke_title", { name: device.name }),
      message: t(device.current ? "revoke_self_message" : "revoke_message"),
      confirmLabel: t("revoke"),
      danger: true,
    });
    if (ok) await run(() => devices.revoke(device.id));
  }

  async function revokeOthers() {
    const ok = await confirm({
      title: t("revoke_others_title"),
      message: t("revoke_others_message"),
      confirmLabel: t("revoke_others"),
      danger: true,
    });
    if (ok) await run(() => devices.revokeOthers());
  }

  function edit(device: Device) {
    editing = device.id;
    name = device.name;
  }

  function save(e: SubmitEvent) {
    e.preventDefault();
    const id = editing;
    if (id === null || !name.trim()) return;
    void run(async () => {
      await devices.rename(id, name.trim());
      editing = null;
    });
  }
</script>

<SettingsPage title={t("devices_title")}>
  <Section title={t("devices_section")}>
    <p class="muted">{t("devices_help")}</p>

    {#each devices.added as device (device.id)}
    <Notice tone="ok" role="status">
      {t("new_device", { name: device.name })}
      {#snippet action()}
        <Button small variant="danger" disabled={busy} onclick={() => revoke(device)}>
          {t("revoke")}
        </Button>
      {/snippet}
    </Notice>
  {/each}

  {#if adding}
    <AddDevice onclose={() => (adding = false)} />
  {:else if session.can("pairing.create")}
    <Button variant="primary" block onclick={() => (adding = true)}>{t("add")}</Button>
  {/if}

  {#if !devices.loaded}
    {#if devices.error}
      <Notice tone="danger" role="alert">
        {errorText(devices.error)}
        {#snippet action()}<Button small onclick={() => devices.load()}>{t("retry")}</Button>{/snippet}
      </Notice>
    {:else}
      <Spinner size={28} label={t("loading")} />
    {/if}
  {/if}

  {#each devices.sorted as device (device.id)}
    <Card>
      {#if editing === device.id}
        <form class="stack" onsubmit={save}>
          <Input label={t("name")} bind:value={name} maxlength={60} required />
          <div class="row">
            <Button type="submit" variant="primary" small {busy}>{t("save")}</Button>
            <Button small onclick={() => (editing = null)}>{t("cancel")}</Button>
          </div>
        </form>
      {:else}
        <div class="device">
          <div class="row">
            <strong>{device.name}</strong>
            {#if device.current}<Chip tone="accent">{t("this_device")}</Chip>{/if}
          </div>
          <p class="muted">
            {device.current ? t("seen_now") : t("seen", { time: formatTime(device.last_seen_at) })}
            · {t("added_on", { time: formatTime(device.created_at) })}
          </p>
          <div class="row">
            {#if session.can("device.rename")}
              <Button small disabled={busy} onclick={() => edit(device)}>{t("rename")}</Button>
            {/if}
            {#if session.can("device.revoke")}
              <Button small variant="danger" disabled={busy} onclick={() => revoke(device)}>
                {t("revoke")}
              </Button>
            {/if}
          </div>
        </div>
      {/if}
    </Card>
  {/each}

  {#if devices.others.length > 0 && session.can("device.revoke")}
    <Button variant="danger" block disabled={busy} onclick={revokeOthers}>
      {t("revoke_others")}
    </Button>
  {/if}

    <InstallHint />
  </Section>

  <Notifications />
</SettingsPage>

<style>
  .device {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    overflow-wrap: anywhere;
  }
</style>
