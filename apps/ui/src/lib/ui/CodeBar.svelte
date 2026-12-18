<script lang="ts">
  import Button from "./Button.svelte";
  import CopyButton from "./CopyButton.svelte";
  import { t } from "./messages";

  /** The header of a block of code: its language, the key to fold it and the one to copy it. */
  let {
    lang,
    text,
    long,
    folded,
    onfold,
    controls,
  }: {
    lang: string;
    text: string;
    /** Long enough to be folded. */
    long: boolean;
    folded: boolean;
    onfold: (folded: boolean) => void;
    /** Id of the code the fold key acts on. */
    controls: string;
  } = $props();

  // The first state only: the block is drawn again, not this key.
  // svelte-ignore state_referenced_locally
  let shut = $state(folded);
  const toggle = () => {
    shut = !shut;
    onfold(shut);
  };
</script>

<span class="lang">{lang}</span>
<span class="keys">
  {#if long}
    <Button small onclick={toggle} aria-expanded={!shut} aria-controls={controls}>
      {shut ? t("code_expand") : t("code_collapse")}
    </Button>
  {/if}
  <CopyButton {text} />
</span>

<style>
  .lang {
    font-family: var(--font-mono);
    font-size: var(--text-2xs);
    text-transform: uppercase;
    letter-spacing: 0.06em;
    color: var(--text-3);
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .keys {
    display: flex;
    gap: var(--space-1);
    margin-left: auto;
  }
</style>
