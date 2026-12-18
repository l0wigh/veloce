<script lang="ts">
  import Notice from "../../lib/ui/Notice.svelte";
  import type { Profile } from "../../lib/proto/Profile";
  import { PROFILES } from "./form";
  import { t } from "./messages";

  let { value = $bindable(), disabled = false }: { value: Profile; disabled?: boolean } = $props();
</script>

<fieldset {disabled}>
  <legend>{t("policy")}</legend>
  {#each PROFILES as profile (profile)}
    <label class:chosen={value === profile} class:danger={profile === "yolo"}>
      <input type="radio" name="policy" value={profile} bind:group={value} />
      <span>
        <strong>{t(`policy_${profile}`)}</strong>
        <small>{t(`policy_${profile}_text`)}</small>
      </span>
    </label>
  {/each}
  {#if value === "yolo"}
    <Notice tone="danger" role="alert">{t("yolo_warning")}</Notice>
  {/if}
</fieldset>

<style>
  fieldset {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    min-width: 0;
    margin: 0;
    padding: 0;
    border: 0;
  }
  legend {
    margin-bottom: var(--space-2);
    padding: 0;
    font-size: var(--text-sm);
    font-weight: 600;
  }
  label {
    display: flex;
    gap: var(--space-3);
    padding: var(--space-3);
    border: var(--hairline) solid var(--border);
    border-radius: var(--radius-sm);
    cursor: pointer;
  }
  .chosen {
    border-color: var(--accent);
    background: var(--accent-soft);
  }
  .danger.chosen {
    border-color: var(--danger);
    background: var(--danger-soft);
  }
  input {
    flex-shrink: 0;
    width: var(--check-size);
    height: var(--check-size);
    margin: var(--space-hair) 0 0;
    accent-color: var(--accent);
  }
  strong,
  small {
    display: block;
  }
  small {
    color: var(--text-2);
  }
</style>
