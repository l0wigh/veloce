<script lang="ts">
  import { chats } from "../../lib/stores";
  import { Button, Card, Chip, Icon, Input, Markdown, Notice, errorText } from "../../lib/ui";
  import { isOne } from "../../lib/i18n";
  import type { Question } from "../../lib/proto/Question";
  import { visible } from "../permissions/visible";
  import Disclosure from "./Disclosure.svelte";
  import { t } from "./messages";
  import {
    allOk,
    blankForm,
    check,
    choiceAt,
    drafts,
    isPicked,
    labelOf,
    pick,
    replies,
    reply,
    said,
    typing,
    type Choice,
    type Form,
    type Series,
    type Word,
  } from "./questions";

  /**
   * A series of `ask_user`, in the thread in place of its call. Waiting: one
   * question at a time, then a summary to send. Answered: one line. Left aside
   * by a message written instead: one line too, read only.
   * `running`: a turn is under way, nothing can be sent.
   */
  let { series, id, bot, running }: { series: Series; id: number; bot: string; running: boolean } = $props();

  const questions = $derived(series.questions);
  const n = $derived(questions.length);

  // ---- What was answered, in words ----
  const word = (w: Word) =>
    ({ yes: t("q_yes"), no: t("q_no"), delegated: t("q_word_decide"), skipped: t("q_word_skipped"), empty: t("q_word_empty") })[w];
  const lines = $derived(
    series.replies
      ? questions.map((q, i) => ({ q, said: series.replies![i] ? said(q, series.replies![i], word) : null }))
      : [],
  );
  const folded = $derived(
    lines
      .map(({ q, said: s }) => {
        const text = s?.kind === "text" ? s.text : (s?.text ?? "").toLowerCase();
        return `${visible(labelOf(q))} : ${visible(text)}`;
      })
      .join(" · "),
  );
  const count = $derived(t(n === 1 ? "q_count_one" : "q_count", { n }));

  // ---- The form, kept while the card lives and when the thread is redrawn ----
  // The form and the step are read once: a card is made for one series.
  // svelte-ignore state_referenced_locally
  const key = `${id}:${series.callId}`;
  // svelte-ignore state_referenced_locally
  const saved = drafts.get(key);
  // svelte-ignore state_referenced_locally
  let form = $state<Form>(saved?.form ?? blankForm(series.questions));
  let step = $state(saved?.step ?? 0);
  let hover = $state<string | null>(null);
  let sending = $state(false);
  let failure = $state<string | null>(null);
  let root = $state<HTMLElement>();

  $effect(() => {
    drafts.set(key, { form: $state.snapshot(form) as Form, step });
  });

  /** The last step is the summary, unless there is only one question. */
  const recap = $derived(n > 1 && step >= n);
  const q = $derived(questions[Math.min(step, n - 1)]);
  const f = $derived(form[Math.min(step, n - 1)]);
  const verdict = $derived(check(q, f));
  const locked = $derived(sending || running);
  const lastQuestion = $derived(step === n - 1);
  const sendsHere = $derived(n === 1 && lastQuestion);

  /** Choices as the card lists them: options, then the free answer; yes and no for a confirm. */
  interface Row {
    choice: Choice;
    label: string;
    description?: string;
    preview?: string;
    recommended: boolean;
    other?: boolean;
    key: string;
  }
  function rowsOf(question: Question): Row[] {
    if (question.kind === "confirm") {
      return [true, false].map((yes) => ({
        choice: { yes },
        label: yes ? t("q_yes") : t("q_no"),
        recommended: question.recommended === (yes ? "yes" : "no"),
        key: yes ? "yes" : "no",
      }));
    }
    const rows: Row[] = (question.options ?? []).map((o) => ({
      choice: { option: o.label },
      label: o.label,
      description: o.description,
      preview: o.preview,
      recommended: question.recommended === o.label,
      key: `o:${o.label}`,
    }));
    if (question.other) rows.push({ choice: { other: true }, label: t("q_other"), recommended: false, other: true, key: "other" });
    return rows;
  }
  const rows = $derived(rowsOf(q));
  const hasPreview = $derived(rows.some((r) => r.preview));
  const multi = $derived(q.kind === "multi");

  /** The option whose preview is shown at the side: the one hovered, else the one chosen. */
  const previewed = $derived.by(() => {
    const byHover = rows.find((r) => r.key === hover);
    if (byHover) return byHover;
    return rows.find((r) => isPicked(f, r.choice) && !r.other) ?? rows.find((r) => r.other && isPicked(f, r.choice));
  });

  function choose(choice: Choice) {
    form[step] = pick(q, f, choice);
    failure = null;
  }
  function setMode(mode: "decide" | "skip") {
    form[step] = { ...f, mode: f.mode === mode ? "" : mode };
    failure = null;
  }

  // ---- Wording of the hints and errors ----
  const unit = $derived(q.unit ? ` ${q.unit}` : "");
  const hint = $derived.by(() => {
    if (q.kind === "multi") {
      const min = Math.max(q.min ?? 1, 1);
      const max = q.max ?? rows.length;
      const have = verdict.count ?? 0;
      const rule =
        min === max ? t("q_hint_multi_exact", { max }) : q.max === undefined ? t("q_hint_multi_min", { min }) : t("q_hint_multi", { min, max });
      return `${rule} · ${t(isOne(have) ? "q_checked_one" : "q_checked", { n: have })}`;
    }
    if (q.kind === "number") {
      const bounds =
        q.min !== undefined && q.max !== undefined
          ? t("q_range", { min: q.min, max: q.max, unit })
          : q.min !== undefined
            ? t("q_range_min", { min: q.min, unit })
            : q.max !== undefined
              ? t("q_range_max", { max: q.max, unit })
              : "";
      const preset = q.default !== undefined ? t("q_default", { value: q.default }) : "";
      return [bounds, preset].filter(Boolean).join(" ");
    }
    return "";
  });
  const problem = $derived.by(() => {
    const p = verdict.problem;
    if (!p) return "";
    if (p.code === "many") return t("q_many", { max: p.max, n: p.n, extra: p.n - p.max });
    if (p.code === "nan") return t("q_nan");
    if (p.code === "long") return t("q_too_long", { max: p.max });
    if (p.min !== undefined && p.max !== undefined) return t("q_range", { min: p.min, max: p.max, unit });
    return p.min !== undefined ? t("q_range_min", { min: p.min, unit }) : t("q_range_max", { max: p.max!, unit });
  });

  // ---- Moving and sending ----
  const ready = $derived(allOk(questions, form));
  function back() {
    if (step > 0) step -= 1;
    failure = null;
  }
  function edit(i: number) {
    step = i;
    failure = null;
  }
  async function submit() {
    if (locked || !ready) return;
    sending = true;
    failure = null;
    try {
      await chats.reply(id, series.callId, replies(questions, form));
      // The reply comes back as a message: the card then folds.
      drafts.delete(key);
    } catch (e) {
      failure = errorText(e);
    } finally {
      sending = false;
    }
  }
  function forward() {
    if (recap || sendsHere) return void submit();
    if (!verdict.ok || locked) return;
    step += 1;
  }

  // ---- The keyboard: only from inside the card, never from a field where keys are letters ----
  function composer() {
    document.querySelector<HTMLTextAreaElement>("[data-composer]")?.focus();
  }
  function onkeydown(e: KeyboardEvent) {
    if (e.defaultPrevented || e.ctrlKey || e.metaKey || e.altKey) return;
    if (e.key === "Escape") {
      e.preventDefault();
      composer();
      return;
    }
    const target = e.target as HTMLElement;
    if (typing(target)) {
      // A short field goes on with Enter; a long one writes a new line.
      if (e.key === "Enter" && target.tagName === "INPUT" && !e.shiftKey) {
        e.preventDefault();
        forward();
      }
      return;
    }
    if (recap) {
      if (e.key === "Enter" && target.tagName !== "BUTTON") {
        e.preventDefault();
        void submit();
      }
      return;
    }
    if (/^[1-9]$/.test(e.key)) {
      const choice = choiceAt(q, Number(e.key));
      if (!choice || locked || f.mode) return;
      e.preventDefault();
      choose(choice);
      const row = rows.find((r) => isPicked(form[step], r.choice) && JSON.stringify(r.choice) === JSON.stringify(choice));
      root?.querySelector<HTMLInputElement>(`input[data-row="${row?.key ?? ""}"]`)?.focus();
    } else if (e.key === "Enter" && target.tagName !== "BUTTON") {
      e.preventDefault();
      forward();
    }
  }

  /** A card that waits takes the focus once, so that the keys work without a click. */
  let focused = false;
  $effect(() => {
    if (focused || !root || series.standing !== "pending") return;
    focused = true;
    root.focus({ preventScroll: true });
  });
</script>

{#snippet sayOf(s: { kind: string; text: string } | null)}
  {#if s?.kind === "delegated"}
    <Chip>{s.text}</Chip>
  {:else if s?.kind === "skipped"}
    <span class="muted-ans">{s.text}</span>
  {:else}
    {visible(s?.text ?? "")}
  {/if}
{/snippet}

{#if series.standing === "answered"}
  <Disclosure>
    {#snippet summary()}
      <span class="ok" aria-hidden="true"><Icon name="check" size={14} /></span>
      <span class="trunc"><strong>{t("q_answered")}</strong> · {folded}</span>
    {/snippet}
    {#snippet aside()}<span class="aside">{count}</span>{/snippet}
    <ul class="rows read" data-series="answered">
      {#each lines as line (line.q.title)}
        <li class="rrow">
          <div class="rq"><Chip>{labelOf(line.q)}</Chip><span class="rtitle">{visible(line.q.title)}</span></div>
          <div class="ra">{@render sayOf(line.said)}</div>
        </li>
      {/each}
    </ul>
  </Disclosure>
{:else if series.standing === "unanswered"}
  <Disclosure>
    {#snippet summary()}
      <Chip>{t("q_ignored")}</Chip>
      <span class="trunc">{count} · {questions.map((x) => visible(labelOf(x))).join(", ")}</span>
    {/snippet}
    <div class="frozen" data-series="unanswered">
      <ul class="frozen-list">
        {#each questions as x (x.title)}
          <li><Chip>{labelOf(x)}</Chip><span>{visible(x.title)}</span></li>
        {/each}
      </ul>
      <p class="muted-ans">{t("q_ignored_body")}</p>
    </div>
  </Disclosure>
{:else}
  <!-- The keys of the card are heard from the controls it holds; the card itself only takes the focus. -->
  <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
  <section
    class="qcard"
    class:has-prev={hasPreview && !recap}
    class:sending
    class:confirm={q.kind === "confirm"}
    data-series="pending"
    data-kind={recap ? "recap" : q.kind}
    aria-label={recap ? t("q_recap") : t("q_label", { n: step + 1, total: n })}
    tabindex="-1"
    bind:this={root}
    {onkeydown}
  >
    <Card>
      <div class="inner">
        <div class="qtop">
          <span class="qstep">
            <span class="qcount">{recap ? t("q_recap") : n > 1 ? t("q_step", { n: step + 1, total: n }) : ""}</span>
            {#if n > 1}
              <span class="segs" aria-hidden="true">
                {#each questions as _, k (k)}
                  <span class="seg" class:done={recap || k < step} class:cur={!recap && k === step}></span>
                {/each}
              </span>
            {/if}
          </span>
          <span class="qchips">
            {#if recap}
              <Chip>{t("q_answers", { n })}</Chip>
            {:else}
              {#if q.header}<Chip>{visible(q.header)}</Chip>{/if}
              {#if q.optional}<Chip>{t("q_optional")}</Chip>{/if}
            {/if}
          </span>
        </div>

        {#if recap}
          <h3 class="qtitle">{t("q_check", { bot })}</h3>
          <ul class="rows">
            {#each questions as x, i (i)}
              {@const s = said(x, reply(x, form[i]), word)}
              <li class="rrow">
                <div class="rq"><Chip>{labelOf(x)}</Chip><span class="rtitle">{visible(x.title)}</span></div>
                <div class="ra">{@render sayOf(s)}</div>
                <Button small disabled={locked} onclick={() => edit(i)} aria-label="{t('q_edit')} : {visible(labelOf(x))}">
                  {t("q_edit")}
                </Button>
              </li>
            {/each}
          </ul>
        {:else}
          <h3 class="qtitle">{visible(q.title)}</h3>
          {#if q.context}<div class="qctx"><Markdown source={q.context} copy /></div>{/if}

          {#if q.kind === "single" || q.kind === "multi" || q.kind === "confirm"}
            <div class="qlayout">
              <div class="qopts" class:dim={!!f.mode} role={multi ? "group" : "radiogroup"} aria-label={visible(q.title)}>
                {#each rows as r (r.key)}
                  {@const on = isPicked(f, r.choice)}
                  <div class="opt" class:rec={r.recommended} class:on role="presentation" onmouseenter={() => (hover = r.key)} onmouseleave={() => (hover = null)}>
                    <label class="opt-row">
                      <input
                        type={multi ? "checkbox" : "radio"}
                        name="q-{series.callId}-{step}"
                        data-row={r.key}
                        checked={on && !f.mode}
                        disabled={locked || !!f.mode}
                        onchange={() => choose(r.choice)}
                      />
                      <span class="opt-text">
                        <span class="opt-label">
                          {visible(r.label)}
                          {#if r.recommended}<Chip tone="ok">{t("q_recommended")}</Chip>{/if}
                        </span>
                        {#if r.description}<small>{visible(r.description)}</small>{/if}
                      </span>
                    </label>
                    {#if r.other && on && !f.mode}
                      <div class="other-wrap">
                        <Input
                          bind:value={form[step].otherText}
                          aria-label={t("q_other_hint")}
                          placeholder={t("q_other_hint")}
                          disabled={locked}
                        />
                      </div>
                    {/if}
                    {#if r.preview && on && !f.mode}
                      <div class="opt-prev"><Markdown source={r.preview} copy /></div>
                    {/if}
                  </div>
                {/each}
              </div>
              {#if hasPreview}
                <aside class="pane" aria-label={t("q_preview")}>
                  <div class="pane-head">{t("q_preview")}{#if previewed?.preview} · {visible(previewed.label)}{/if}</div>
                  {#if previewed?.preview}
                    <Markdown source={previewed.preview} copy />
                  {:else}
                    <p class="pane-empty">{previewed?.other ? t("q_preview_other") : t("q_preview_empty")}</p>
                  {/if}
                </aside>
              {/if}
            </div>
            {#if multi}
              <div class="qfield">
                <span class="hint">{hint}</span>
                {#if problem}<span class="err" role="alert"><Icon name="close" size={12} />{problem}</span>{/if}
              </div>
            {/if}
          {:else if q.kind === "text"}
            <div class="qfield" class:dim={!!f.mode}>
              <Input
                bind:value={form[step].text}
                multiline={!!q.long}
                rows={q.long ? 5 : 1}
                aria-label={t("q_text_label")}
                placeholder={q.placeholder ?? ""}
                disabled={locked || !!f.mode}
                error={problem || undefined}
              />
            </div>
          {:else if q.kind === "number"}
            <div class="qfield" class:dim={!!f.mode}>
              <div class="numbox" aria-invalid={!!problem}>
                <input
                  type="text"
                  inputmode="decimal"
                  aria-label={visible(q.title)}
                  placeholder={q.placeholder ?? ""}
                  bind:value={form[step].text}
                  disabled={locked || !!f.mode}
                />
                {#if q.unit}<span class="unit">{visible(q.unit)}</span>{/if}
              </div>
              <span class="hint">{hint}</span>
              {#if problem}<span class="err" role="alert"><Icon name="close" size={12} />{problem}</span>{/if}
            </div>
          {/if}

          {#if f.mode}
            <p class="qmode" role="status">
              {f.mode === "decide" ? t("q_decided", { bot }) : t("q_skipped_note", { bot })}
            </p>
          {/if}
        {/if}

        {#if failure}
          <Notice tone="danger" role="alert">
            <strong>{t("q_failed")} : {visible(failure)}</strong> {t("q_kept")}
          </Notice>
        {/if}

        <footer class="qfoot">
          <div class="qalt">
            {#if !recap}
              <Button disabled={locked} aria-pressed={f.mode === "decide"} onclick={() => setMode("decide")}>
                {t("q_decide")}
              </Button>
              {#if q.optional}
                <Button disabled={locked} aria-pressed={f.mode === "skip"} onclick={() => setMode("skip")}>
                  {t("q_skip")}
                </Button>
              {/if}
            {/if}
          </div>
          <div class="qnav">
            {#if n > 1}
              <Button disabled={locked || step === 0} onclick={back}>{t("q_prev")}</Button>
            {/if}
            {#if recap || sendsHere}
              <Button variant="primary" busy={sending} disabled={locked || !ready} onclick={submit}>
                {sending ? t("q_sending") : failure ? t("q_retry") : t("q_send")}
              </Button>
            {:else}
              <Button variant="primary" disabled={locked || !verdict.ok} onclick={forward}>
                {lastQuestion ? t("q_to_recap") : t("q_next")}
              </Button>
            {/if}
          </div>
        </footer>
        {#if running && !sending}<p class="hint">{t("q_busy")}</p>{/if}
      </div>
    </Card>
  </section>
{/if}

<style>
  .qcard {
    container: qc / inline-size;
    width: 100%;
    min-width: 0;
    outline: none;
  }
  .qcard:focus-visible > :global(.card) {
    border-color: var(--accent-border);
  }
  .inner {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    min-width: 0;
  }
  .qtop {
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex-wrap: wrap;
    gap: var(--space-2) var(--space-3);
  }
  .qstep {
    display: inline-flex;
    align-items: center;
    gap: var(--space-3);
  }
  .qcount {
    color: var(--text-2);
    font-size: var(--text-xs);
    font-weight: 600;
    font-variant-numeric: tabular-nums;
  }
  .segs {
    display: inline-flex;
    gap: 4px;
  }
  .seg {
    width: 22px;
    height: 6px;
    border-radius: 3px;
    background: var(--diode-off);
  }
  .seg.done {
    background: var(--accent);
  }
  .seg.cur {
    background: var(--panel-bg);
    box-shadow: inset 0 0 0 1.5px var(--accent);
  }
  .qchips {
    display: inline-flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .qtitle {
    margin: 0;
    font-size: var(--text-md);
    font-weight: 600;
    line-height: 1.4;
    overflow-wrap: anywhere;
  }
  .qctx {
    color: var(--text-2);
    font-size: var(--text-body);
    line-height: 1.55;
    min-width: 0;
  }

  /* Choices */
  .qlayout {
    display: grid;
    gap: var(--space-3);
    min-width: 0;
  }
  .qopts {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    min-width: 0;
  }
  .dim {
    opacity: 0.45;
  }
  .opt {
    min-width: 0;
    background: var(--surface-2);
    border: 1px solid var(--line);
    border-radius: var(--radius-sm);
  }
  @media (hover: hover) and (pointer: fine) {
    .opt:hover {
      border-color: var(--line-strong);
    }
  }
  .opt.rec {
    border-color: color-mix(in srgb, var(--accent) 55%, transparent);
  }
  .opt.on {
    background: var(--accent-soft);
    border-color: var(--accent);
    box-shadow: 0 0 0 1px var(--accent);
  }
  .opt-row {
    display: flex;
    align-items: flex-start;
    gap: var(--space-3);
    min-height: var(--touch);
    padding: 10px 12px;
    border-radius: var(--radius-sm);
    cursor: pointer;
  }
  .opt-row:has(input:focus-visible) {
    outline: 2px solid var(--accent-focus);
    outline-offset: 2px;
  }
  .opt-row input {
    flex-shrink: 0;
    width: 18px;
    height: 18px;
    margin: 2px 0 0;
    accent-color: var(--accent);
  }
  .opt-text {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }
  .opt-label {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: var(--space-2);
    font-size: var(--text-md);
    font-weight: 550;
    line-height: 1.4;
    overflow-wrap: anywhere;
  }
  .opt-text small {
    color: var(--text-2);
    font-size: var(--text-sm);
    line-height: 1.45;
  }
  .opt-prev,
  .other-wrap {
    padding: 0 12px 12px 42px;
  }
  .opt-prev {
    display: none;
  }
  .pane {
    display: none;
    flex-direction: column;
    gap: var(--space-2);
    min-width: 0;
    align-self: stretch;
    padding: 12px;
    border: 1px solid var(--line);
    border-radius: var(--radius-sm);
    background: var(--surface-2);
  }
  .pane-head {
    color: var(--text-2);
    font-size: var(--text-xs);
    font-weight: 600;
  }
  .pane-empty {
    margin: 0;
    color: var(--text-3);
    font-size: var(--text-sm);
  }
  @container qc (min-width: 600px) {
    .has-prev .qlayout {
      grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
    }
    .has-prev .pane {
      display: flex;
    }
    .confirm .qopts {
      flex-direction: row;
    }
    .confirm .opt {
      flex: 1;
    }
  }
  @container qc (max-width: 599px) {
    .opt.on .opt-prev {
      display: block;
    }
    .opt-row {
      min-height: 44px;
    }
  }

  /* Fields */
  .qfield {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
  }
  .numbox {
    display: flex;
    align-items: stretch;
    width: 240px;
    max-width: 100%;
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--recessed);
    box-shadow: var(--recess-shadow);
  }
  .numbox:focus-within {
    border-color: var(--accent);
  }
  .numbox[aria-invalid="true"] {
    border-color: var(--danger);
  }
  .numbox input {
    flex: 1;
    min-width: 0;
    min-height: var(--touch);
    padding: var(--space-2) var(--space-3);
    border: 0;
    background: transparent;
    color: var(--text-1);
    font: inherit;
    font-size: var(--text-field);
    font-variant-numeric: tabular-nums;
    outline: none;
  }
  .unit {
    display: flex;
    align-items: center;
    padding: 0 var(--space-3);
    border-left: 1px solid var(--border);
    color: var(--text-2);
    font-size: var(--text-sm);
  }
  .hint {
    margin: 0;
    color: var(--text-2);
    font-size: var(--text-xs);
  }
  .err {
    display: flex;
    align-items: center;
    gap: 6px;
    color: var(--danger);
    font-size: var(--text-xs);
  }
  .qmode {
    margin: 0;
    padding: 8px 12px;
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--surface-2);
    color: var(--text-2);
    font-size: var(--text-sm);
  }
  .sending .qopts,
  .sending .rows {
    opacity: 0.6;
  }

  /* Foot: the alternatives on the left, the way on on the right */
  .qfoot {
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex-wrap: wrap;
    gap: var(--space-3);
    padding-top: var(--space-1);
  }
  .qalt,
  .qnav {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: var(--space-2);
  }
  @container qc (max-width: 599px) {
    .qfoot {
      flex-direction: column;
      align-items: stretch;
      gap: var(--space-2);
    }
    .qalt {
      display: grid;
      grid-template-columns: 1fr 1fr;
    }
    .qalt:has(> :global(:only-child)) {
      grid-template-columns: 1fr;
    }
    .qnav {
      display: grid;
      grid-template-columns: 1fr 1.4fr;
    }
    .qnav:has(> :global(:only-child)) {
      grid-template-columns: 1fr;
    }
    .qfoot :global(.key) {
      min-height: 44px;
    }
    .qalt :global(.key) {
      min-height: var(--touch);
    }
    .rrow :global(.key) {
      min-height: var(--touch);
    }
  }

  /* Summary, and the folded forms */
  .rows {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .read {
    padding: var(--space-3);
  }
  .rrow {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
    align-items: center;
    gap: 4px var(--space-3);
    padding: 10px 12px;
    background: var(--surface-2);
    border: 1px solid var(--line);
    border-radius: var(--radius-sm);
  }
  .rq {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    min-width: 0;
  }
  .rtitle {
    overflow: hidden;
    color: var(--text-2);
    font-size: var(--text-sm);
    text-overflow: ellipsis;
    white-space: nowrap;
    min-width: 0;
  }
  .ra {
    grid-column: 1;
    font-size: var(--text-md);
    font-weight: 550;
    overflow-wrap: anywhere;
  }
  .rrow :global(.key) {
    grid-column: 2;
    grid-row: 1 / span 2;
  }
  @container qc (max-width: 599px) {
    .rq {
      flex-direction: column;
      align-items: flex-start;
      gap: 4px;
    }
    .rtitle {
      white-space: normal;
    }
  }
  .muted-ans {
    margin: 0;
    color: var(--text-3);
    font-weight: 400;
  }
  .ok {
    display: inline-flex;
    color: var(--accent-text);
  }
  .trunc {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    min-width: 0;
  }
  .aside {
    color: var(--text-3);
    font-size: var(--text-2xs);
  }
  .frozen {
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: var(--space-3);
  }
  .frozen-list {
    display: flex;
    flex-direction: column;
    gap: 8px;
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .frozen-list li {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
    color: var(--text-2);
    font-size: var(--text-sm);
  }
  .frozen-list li span:last-child {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    min-width: 0;
  }
</style>
