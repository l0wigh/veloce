<script lang="ts">
  import { t } from "./voiceMessages";

  // Twelve bars per voice, as high as the sound of now.
  let { user, bot, name }: { user: number; bot: number; name: string } = $props();

  const SHAPE = [0.42, 0.64, 0.82, 0.94, 0.76, 1, 0.88, 0.96, 0.78, 0.86, 0.62, 0.44];
  const REST = 0.2;
  const height = (level: number, share: number) =>
    REST + (1 - REST) * Math.min(1, Math.max(0, level || 0)) * share;
  const meters = $derived([
    { who: "user", label: t("you"), level: user },
    { who: "bot", label: name, level: bot },
  ]);
</script>

<div class="group" aria-hidden="true">
  {#each meters as meter (meter.who)}
    <div class="meter {meter.who}" class:on={meter.level > 0} data-meter={meter.who}>
      <span class="label">{meter.label}</span>
      <span class="bars">
        {#each SHAPE as share, i (i)}
          <i data-bar style="transform: scaleY({height(meter.level, share).toFixed(3)})"></i>
        {/each}
      </span>
    </div>
  {/each}
</div>

<style>
  .group {
    display: flex;
    flex-shrink: 0;
    gap: var(--space-2);
  }
  .meter {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    min-width: 132px;
    padding: 6px 9px;
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
    background: var(--canvas);
  }
  .label {
    flex-shrink: 0;
    max-width: 72px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--text-2);
    font-size: var(--text-2xs);
    font-weight: 600;
  }
  .bars {
    display: grid;
    flex: 1;
    grid-template-columns: repeat(12, 1fr);
    gap: 2px;
    height: 16px;
  }
  i {
    border-radius: 1.5px;
    background: var(--border-strong);
    transform-origin: bottom;
    transition: transform var(--dur-fast) linear;
  }
  .user.on {
    border-color: var(--accent-border);
  }
  .user.on .label {
    color: var(--accent-text);
  }
  .user.on i {
    background: var(--accent);
  }
  .bot.on {
    border-color: var(--success-border);
  }
  .bot.on .label {
    color: var(--success-text);
  }
  .bot.on i {
    background: var(--success);
  }
  @media (max-width: 640px) {
    .group {
      display: grid;
      grid-template-columns: repeat(2, minmax(0, 1fr));
    }
    .meter {
      min-width: 0;
    }
  }
</style>
