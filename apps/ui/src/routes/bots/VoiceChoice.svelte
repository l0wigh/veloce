<script lang="ts">
  import { onMount } from "svelte";
  import { Button, Select, showError } from "../../lib/ui";
  import type { VoiceControl } from "../../lib/voice/types";
  import { t } from "./messages";

  // The voice of a bot during a call, to be heard before it is saved.
  let {
    value = $bindable(),
    disabled = false,
    voice,
  }: { value: string; disabled?: boolean; voice: VoiceControl } = $props();

  onMount(() => void voice.load());

  const status = $derived(voice.status);
  const options = $derived([
    { value: "", label: t("voice_general") },
    ...(status?.voices ?? []).map((name) => ({ value: name, label: name })),
  ]);
  // A name written by hand that the server does not have: the general voice.
  $effect(() => {
    if (status && value && !status.voices.includes(value)) value = "";
  });

  let playing = $state(false);
  async function listen() {
    playing = true;
    try {
      await voice.sample(t("voice_sample"), value || undefined);
    } catch (e) {
      showError(e);
    } finally {
      playing = false;
    }
  }
</script>

{#if status}
  <div class="stack">
    <Select label={t("voice")} {options} bind:value {disabled} />
    {#if status.output.engine === "local"}
      <div><Button busy={playing} onclick={listen}>{t("voice_listen")}</Button></div>
    {:else}
      <small class="muted">{t("voice_elsewhere")}</small>
    {/if}
  </div>
{/if}
