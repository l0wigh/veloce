<script lang="ts">
  import { enable, subscription, support } from "../../../lib/push";
  import { router } from "../../../lib/router/router.svelte";
  import { bots, client, prefs, session } from "../../../lib/stores";
  import { Button, Card, Chip, Icon, showError } from "../../../lib/ui";
  import { install } from "../../settings/install.svelte";
  import { flow } from "../flow.svelte";
  import { cardWanted, doneCount, items, nothingLeft, publicLink, type Id } from "./logic";
  import { t } from "./messages";

  const icons = { phone: "phone", install: "upgrade", push: "bell", voice: "mic" } as const;

  interface Checks {
    otherDevice?: boolean;
    publicAddress?: boolean;
    pushAvailable?: boolean;
    subscribed?: boolean;
    key?: string;
  }

  const wanted = $derived(cardWanted(flow.saved, bots));
  // `null` until the server has answered: no line changes under the finger.
  let checks = $state.raw<Checks | null>(null);
  let permission = $state(support());
  let busy = $state(false);

  async function devices(): Promise<Checks> {
    if (!session.can("device.list") || !session.can("pairing.create")) return {};
    const list = await client.call("device.list");
    const otherDevice = list.some((d) => !d.current);
    if (otherDevice) return { otherDevice };
    return {
      otherDevice,
      publicAddress: publicLink(location.href) || (session.info?.public_address ?? undefined),
    };
  }

  async function notifications(): Promise<Checks> {
    if (!session.can("push.status") || support() !== "ok") return {};
    const endpoint = (await subscription())?.endpoint;
    const found = await client.call("push.status", { endpoint, lang: prefs.locale });
    return {
      pushAvailable: found.available,
      subscribed: found.subscribed,
      key: found.key ?? undefined,
    };
  }

  // Effects run once the list is on screen. Nothing is asked without the card.
  $effect(() => {
    if (!wanted || !session.info) return;
    let alive = true;
    // A failed check leaves its line to do.
    void Promise.allSettled([devices(), notifications()]).then((found) => {
      if (!alive) return;
      checks = Object.assign({}, ...found.map((f) => (f.status === "fulfilled" ? f.value : {})));
    });
    return () => (alive = false);
  });

  const lines = $derived(
    items({
      ...checks,
      canPair: session.can("device.list") && session.can("pairing.create"),
      canPush: session.can("push.status"),
      canVoice: session.can("voice.status"),
      installed: install.done,
      secure: window.isSecureContext,
      support: permission,
      voiceSeen: flow.saved.cardDone.includes("voice"),
    }),
  );
  const count = $derived(doneCount(lines));

  // Everything done: put away for good, so that nothing is asked any more.
  $effect(() => {
    if (wanted && checks && count === lines.length) flow.set({ cardHidden: true });
  });

  async function notify(key: string) {
    busy = true;
    try {
      // Called from the click: the browser then asks.
      if (await enable(client, key, prefs.locale)) checks = { ...checks, subscribed: true };
    } catch (e) {
      showError(e);
    } finally {
      permission = support();
      busy = false;
    }
  }

  function act(id: Id) {
    if (id === "phone") router.navigate("/settings/devices");
    else if (id === "install") {
      // Without an offer from the browser, the settings say how.
      if (install.offer) void install.prompt().catch(showError);
      else router.navigate("/settings/application");
    } else if (id === "push") {
      if (checks?.key) void notify(checks.key);
      else router.navigate("/settings/devices");
    } else {
      flow.set({ cardDone: [...flow.saved.cardDone, "voice"] });
      router.navigate("/settings/voice");
    }
  }
</script>

{#if wanted && checks && !nothingLeft(lines)}
  <Card>
    <section aria-labelledby="finish-title">
      <header>
        <div class="words">
          <h2 id="finish-title">{t("title")}</h2>
          <p class="muted">{t("sub")}</p>
        </div>
        <Chip tone="ok">{t("count", { n: count, total: lines.length })}</Chip>
        <Button small onclick={() => flow.set({ cardHidden: true })}>{t("hide")}</Button>
      </header>
      <ul>
        {#each lines as line (line.id)}
          <li class={line.state}>
            <Icon name={line.state === "done" ? "check" : icons[line.id]} />
            <div class="words">
              <strong>{t(line.id)}</strong>
              <p class="muted">
                {line.state === "unavailable" ? t(line.reason) : t(`${line.id}_desc`)}
              </p>
            </div>
            {#if line.state === "todo"}
              <Button
                small
                busy={busy && line.id === "push"}
                aria-label={t("named", { action: t("todo"), title: t(line.id) })}
                onclick={() => act(line.id)}
              >
                {t("todo")}
              </Button>
            {:else}
              <Chip tone={line.state === "done" ? "ok" : undefined}>{t(line.state)}</Chip>
            {/if}
          </li>
        {/each}
      </ul>
    </section>
  </Card>
{/if}

<style>
  header,
  li {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-3);
  }
  .words {
    flex: 1 1 180px;
    min-width: 0;
  }
  h2 {
    font-size: var(--text-md);
  }
  p {
    font-size: var(--text-xs);
  }
  strong {
    font-size: var(--text-sm);
    font-weight: 600;
  }
  ul {
    margin: var(--space-3) 0 0;
    padding: 0;
    list-style: none;
  }
  li {
    min-height: var(--touch);
    padding: var(--space-3) 0 0;
    margin-top: var(--space-3);
    border-top: var(--hairline) solid var(--border);
  }
  li > :global(svg) {
    color: var(--text-3);
  }
  li.done > :global(svg) {
    color: var(--success-text);
  }
</style>
