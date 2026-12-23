<script lang="ts">
  import type { CronJob } from "../../lib/proto/CronJob";
  import { bots, conversations, cronjobs } from "../../lib/stores";
  import { Button, Checkbox, errorText, Input, Modal, Notice, Select, toasts } from "../../lib/ui";
  import { t } from "./messages";

  // A new job, or the change of one: its bot and its name then stay.
  let { job, onclose }: { job?: CronJob; onclose: () => void } = $props();

  // The form starts from the job as it was when it opened: the page behind
  // reads the jobs again while it is typed.
  // svelte-ignore state_referenced_locally
  const old = job;
  let bot = $state(old?.bot ?? bots.names[0] ?? "");
  let name = $state(old?.name ?? "");
  let schedule = $state(old?.schedule ?? "");
  let prompt = $state(old?.prompt ?? "");
  const shared = old && !old.title && !old.dedicated && old.conversation ? String(old.conversation) : "";
  /** The choice of a new conversation at each run: no id is negative. */
  const EACH = "-1";
  let conversation = $state(old?.title ? EACH : shared);
  let title = $state(old?.title ?? "");
  let overlap = $state(old?.on_overlap ?? "skip");
  let catchUp = $state(old?.catch_up ?? false);
  let busy = $state(false);
  let failed = $state("");

  const complete = $derived(
    bot !== "" && name.trim() !== "" && schedule.trim() !== "" && prompt.trim() !== "" &&
      (conversation !== EACH || title.trim() !== ""),
  );
  const places = $derived.by(() => {
    const list = conversations.list
      .filter((c) => c.bot === bot && !(old?.dedicated && c.id === old.conversation))
      .map((c) => ({ value: String(c.id), label: `${c.title || t("untitled")} (#${c.id})` }));
    // Not in the list: kept as it is.
    if (shared && !list.some((c) => c.value === shared)) {
      list.unshift({ value: shared, label: `#${shared}` });
    }
    return [
      { value: "", label: t("own_conversation") },
      { value: EACH, label: t("new_conversation") },
      ...list,
    ];
  });

  async function save(event: SubmitEvent) {
    event.preventDefault();
    if (!complete || busy) return;
    busy = true;
    failed = "";
    const change = {
      schedule: schedule.trim(),
      prompt: prompt.trim(),
      conversation: conversation === EACH ? undefined : conversation || undefined,
      title: conversation === EACH ? title.trim() : undefined,
      catch_up: catchUp,
      on_overlap: overlap,
    };
    try {
      if (old) await cronjobs.update(old.id, change);
      else await cronjobs.add({ bot, name: name.trim(), ...change });
      toasts.show(t(old ? "saved" : "added"), "ok");
      onclose();
    } catch (e) {
      // Shown here: a toast would be under the window.
      failed = errorText(e);
    } finally {
      busy = false;
    }
  }
</script>

<Modal title={old ? t("edit_title", { name: old.name }) : t("add_title")} {onclose}>
  <form class="stack" onsubmit={save}>
    {#if !old}
      <Select
        label={t("bot")}
        options={bots.names.map((b) => ({ value: b, label: b }))}
        bind:value={bot}
        onchange={() => (conversation = "")}
      />
      <Input label={t("name")} autocomplete="off" bind:value={name} />
    {/if}
    <Input label={t("schedule")} autocomplete="off" mono hint={t("schedule_help")} bind:value={schedule} />
    <Input label={t("prompt")} multiline bind:value={prompt} />
    <Select
      label={t("conversation")}
      options={places}
      bind:value={conversation}
      onchange={(value) => {
        if (value === EACH && !title) title = `${name.trim() || bot} ({date})`;
      }}
    />
    {#if conversation === EACH}
      <Input label={t("new_title")} hint={t("new_title_help")} autocomplete="off" bind:value={title} />
    {/if}
    <Select
      label={t("overlap")}
      options={[
        { value: "skip", label: t("overlap_skip") },
        { value: "allow", label: t("overlap_allow") },
      ]}
      bind:value={overlap}
    />
    <Checkbox label={t("catch_up")} hint={t("catch_up_hint")} bind:checked={catchUp} />
    {#if failed}<Notice tone="danger" role="alert">{failed}</Notice>{/if}
    <div class="end">
      <Button onclick={onclose}>{t("cancel")}</Button>
      <Button type="submit" variant="primary" {busy} disabled={!complete}>{t(old ? "save" : "add")}</Button>
    </div>
  </form>
</Modal>

<style>
  .end {
    display: flex;
    justify-content: flex-end;
    flex-wrap: wrap;
    gap: var(--space-2);
  }
  /* A long title of a conversation does not widen the window. */
  form :global(select) {
    width: 100%;
    min-width: 0;
  }
</style>
