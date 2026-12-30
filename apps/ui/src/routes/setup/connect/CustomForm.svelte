<script lang="ts">
  // Another service compatible with OpenAI: its key, if any, is typed at the next step.
  import { onDestroy } from "svelte";
  import { client } from "../../../lib/stores";
  import { Button, errorText, Input, Notice } from "../../../lib/ui";
  import Checkbox from "../../../lib/ui/Checkbox.svelte";
  import { keyVariable, toName } from "../../settings/helpers";
  import { flow } from "../flow.svelte";
  import { net } from "../net.svelte";
  import { t } from "./messages";

  let { names }: { names: string[] } = $props();

  let name = $state("");
  let url = $state("");
  let needsKey = $state(true);
  let busy = $state(false);
  let error = $state("");
  let alive = true;
  onDestroy(() => (alive = false));

  const newName = $derived(toName(name));
  const taken = $derived(names.includes(newName));
  const goodUrl = $derived(/^https?:\/\/[^/\s]+\S*$/.test(url.trim()));
  const ready = $derived(!!newName && !taken && goodUrl && net.ok);

  async function add(event: SubmitEvent) {
    event.preventDefault();
    if (busy || !ready) return;
    busy = true;
    error = "";
    const added = newName;
    try {
      await client.call("provider.add", {
        name: added,
        kind: "openai",
        base_url: url.trim(),
        // Empty, not absent: absent would give it a key.
        key_env: needsKey ? keyVariable(added) : "",
      });
      if (alive) flow.choose(added);
    } catch (e) {
      if (alive) error = errorText(e);
    } finally {
      busy = false;
    }
  }
</script>

<form class="stack" onsubmit={add}>
  <Input
    label={t("service_name")}
    autocapitalize="off"
    spellcheck={false}
    bind:value={name}
    error={taken ? t("service_taken") : undefined}
    hint={newName && newName !== name ? t("service_name_hint", { name: newName }) : t("service_name_rule")}
  />
  <Input
    type="url"
    label={t("service_url")}
    autocapitalize="off"
    spellcheck={false}
    bind:value={url}
    error={url && !goodUrl ? t("service_url_bad") : undefined}
    hint={t("service_url_hint")}
  />
  <Checkbox label={t("service_needs_key")} hint={t("service_needs_key_hint")} bind:checked={needsKey} />
  {#if error}<Notice tone="danger" role="alert">{error}</Notice>{/if}
  <div><Button type="submit" variant="primary" {busy} disabled={!ready}>{t("service_add")}</Button></div>
</form>
