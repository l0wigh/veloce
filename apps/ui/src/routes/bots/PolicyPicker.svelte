<script lang="ts">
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
    <p role="alert">{t("yolo_warning")}</p>
  {/if}
</fieldset>

<style>
  fieldset {
    display: flex;
    flex-direction: column;
    gap: var(--v-space-2);
    min-width: 0;
    margin: 0;
    padding: 0;
    border: 0;
  }
  legend {
    margin-bottom: var(--v-space-2);
    padding: 0;
    font-size: var(--v-text-sm);
    font-weight: 600;
  }
  label {
    display: flex;
    gap: var(--v-space-3);
    padding: var(--v-space-3);
    border: 1px solid var(--v-border);
    border-radius: var(--v-radius-sm);
    cursor: pointer;
  }
  .chosen {
    border-color: var(--v-accent);
    background: var(--v-accent-soft);
  }
  .danger.chosen {
    border-color: var(--v-danger);
    background: var(--v-danger-soft);
  }
  input {
    flex-shrink: 0;
    width: 18px;
    height: 18px;
    margin: 2px 0 0;
    accent-color: var(--v-accent);
  }
  strong,
  small {
    display: block;
  }
  small {
    color: var(--v-muted);
  }
  p {
    padding: var(--v-space-3);
    border: 1px solid var(--v-danger);
    border-radius: var(--v-radius-sm);
    color: var(--v-danger);
    font-weight: 600;
  }
</style>
