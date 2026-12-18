<script lang="ts">
  import { bots, session } from "../../lib/stores";
  import { Avatar, BotFrame, CopyButton } from "../../lib/ui";
  import { t as words } from "../../lib/ui/messages";
  import { t } from "./messages";

  /**
   * The conversation's info card, under the top bar: the bot, its model, the
   * working folder. It closes on Escape or a tap outside; the top bar toggles it
   * itself, so a tap there is not "outside".
   */
  let {
    bot,
    folder,
    model,
    island,
    onclose,
  }: {
    bot: string;
    folder: string;
    /** The conversation's own model; without it, the bot's. */
    model?: string;
    /** The top bar: the card opens just under it. */
    island?: HTMLElement;
    onclose: () => void;
  } = $props();

  // Without a model of its own, the conversation follows its bot: show which.
  let botModel = $state<string | undefined>();
  $effect(() => {
    const name = bot;
    botModel = undefined;
    if (model || !name || session.status !== "open" || !session.can("bot.get")) return;
    let current = true;
    bots
      .get(name)
      .then((d) => {
        if (current) botModel = d.spec.model;
      })
      .catch(() => {});
    return () => {
      current = false;
    };
  });
  const shown = $derived(model || botModel || words("model_default"));

  // Measured from the bar when it is there (it shrinks while scrolling), else from the tokens.
  let top = $state<number | undefined>();
  const place = (card: HTMLElement) => {
    const zone = card.offsetParent as HTMLElement | null;
    const measure = () => {
      if (!island || !zone) return;
      top = island.getBoundingClientRect().bottom - zone.getBoundingClientRect().top + 8;
    };
    const observer = new ResizeObserver(measure);
    if (island) observer.observe(island);
    measure();
    addEventListener("resize", measure);
    return () => {
      observer.disconnect();
      removeEventListener("resize", measure);
    };
  };

  const opener = document.activeElement as HTMLElement | null;

  const attach = (node: HTMLElement) => {
    node.focus({ preventScroll: true });
    const outside = (e: Event) => {
      const target = e.target as Node;
      if (!node.contains(target) && !island?.contains(target)) onclose();
    };
    const escape = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || e.defaultPrevented) return;
      // A modal over the card closes first.
      if (document.querySelector("dialog[open]")) return;
      onclose();
    };
    document.addEventListener("pointerdown", outside, true);
    document.addEventListener("keydown", escape);
    return () => {
      document.removeEventListener("pointerdown", outside, true);
      document.removeEventListener("keydown", escape);
      const active = document.activeElement;
      if (opener?.isConnected && (active === document.body || node.contains(active))) {
        opener.focus({ preventScroll: true });
      }
    };
  };
</script>

<div class="place" style:top={top === undefined ? undefined : `${top}px`} {@attach place}>
  <div class="card" role="dialog" aria-label={t("info_title")} tabindex="-1" {@attach attach}>
    <div class="who">
      <BotFrame size="sm" {bot}><Avatar {bot} size={12} /></BotFrame>
      <div class="names">
        <strong>{bot}</strong>
        <span title={t("info_model")}>{shown}</span>
      </div>
    </div>
    <div class="folder">
      <div class="label">{t("info_folder")}</div>
      <div class="path">
        <code>{folder}</code>
        <CopyButton text={folder} />
      </div>
    </div>
  </div>
</div>

<style>
  /* Under the top bar, in the column of the thread: same gutters. */
  .place {
    position: absolute;
    top: calc(var(--island-top, 8px) + var(--island-height, 56px) + 8px);
    right: 0;
    left: 0;
    z-index: calc(var(--z-island, 3) + 1);
    padding: 0 var(--space-4);
    pointer-events: none;
  }
  @media (min-width: 800px) {
    .place {
      padding: 0 var(--space-5);
    }
  }
  /* The same surface as the floating cards of the prompt. */
  .card {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    max-width: var(--column-width);
    margin: 0 auto;
    padding: var(--space-3) var(--space-4);
    border: 1px solid var(--line-strong);
    border-radius: var(--radius-lg);
    background: var(--card);
    box-shadow: var(--float-shadow);
    pointer-events: auto;
    outline: none;
  }
  .who {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    min-width: 0;
  }
  .names {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }
  .names strong,
  .names span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .names span {
    color: var(--text-2);
    font-size: var(--text-sm);
  }
  .label {
    margin-bottom: var(--space-1);
    color: var(--text-2);
    font-size: var(--text-xs);
    font-weight: 600;
  }
  .path {
    display: flex;
    align-items: flex-start;
    gap: var(--space-3);
  }
  .path code {
    flex: 1;
    min-width: 0;
    padding-top: 4px;
    font-family: var(--font-mono);
    font-size: var(--text-sm);
    overflow-wrap: anywhere;
  }
</style>
