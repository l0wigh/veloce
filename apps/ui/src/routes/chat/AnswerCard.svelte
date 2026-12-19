<script lang="ts">
  import type { Question } from "../../lib/proto/Question";
  import type { Reply } from "../../lib/proto/Reply";
  import { Chip, Icon } from "../../lib/ui";
  import { visible } from "../permissions/visible";
  import { t } from "./messages";
  import { labelOf, said, type Word } from "./questions";

  /**
   * What the human answered to a series of `ask_user`: a compact bubble on the
   * right, each question with its answer. Drawn from the replies, not from the
   * text the model reads.
   */
  let { questions, replies, bot }: { questions: Question[]; replies: Reply[]; bot: string } = $props();

  const word = (w: Word) =>
    ({ yes: t("q_yes"), no: t("q_no"), delegated: t("q_word_decide"), skipped: t("q_word_skipped"), empty: t("q_word_empty") })[w];
  const lines = $derived(
    questions.map((q, i) => ({ q, said: replies[i] ? said(q, replies[i], word) : null })),
  );
</script>

<div class="user-row">
  <div class="bubble" data-answers>
    <div class="head"><Icon name="check" size={14} />{t("q_reply_title", { bot })}</div>
    <dl>
      {#each lines as line (line.q.title)}
        <dt>{visible(labelOf(line.q))}</dt>
        <dd>
          {#if line.said?.kind === "delegated"}
            <Chip>{line.said.text}</Chip>
          {:else if line.said?.kind === "skipped"}
            <span class="muted">{line.said.text}</span>
          {:else}
            {visible(line.said?.text ?? "")}
          {/if}
        </dd>
      {/each}
    </dl>
  </div>
</div>

<style>
  .user-row {
    display: flex;
    flex-direction: column;
    align-items: flex-end;
    gap: 5px;
    width: 100%;
    min-width: 0;
  }
  .bubble {
    display: flex;
    flex-direction: column;
    gap: 6px;
    max-width: var(--message-max);
    padding: 10px 13px;
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
    background: var(--card);
    font-size: var(--text-body);
    line-height: 1.52;
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .head {
    display: flex;
    align-items: center;
    gap: 6px;
    color: var(--text-2);
    font-size: var(--text-xs);
    font-weight: 600;
  }
  dl {
    display: grid;
    grid-template-columns: auto minmax(0, 1fr);
    gap: 3px 12px;
    margin: 0;
    font-size: var(--text-sm);
  }
  dt {
    color: var(--text-3);
  }
  dd {
    margin: 0;
    overflow-wrap: anywhere;
  }
  .muted {
    color: var(--text-3);
  }
</style>
