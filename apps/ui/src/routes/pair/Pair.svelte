<script lang="ts">
  // Minimal version: the "pair" track replaces this folder.
  import { HttpError } from "../../lib/rpc/http";
  import { session } from "../../lib/stores";
  import Button from "../../lib/ui/Button.svelte";
  import Input from "../../lib/ui/Input.svelte";
  import Page from "../../lib/ui/Page.svelte";
  import { errorText } from "../../lib/ui/toast.svelte";
  import { t } from "./messages";

  let code = $state("");
  let busy = $state(false);
  let error = $state("");

  async function connect(secret: string) {
    busy = true;
    error = "";
    try {
      await session.pair(secret);
    } catch (e) {
      const status = e instanceof HttpError ? e.status : 0;
      error = status === 403 ? t("refused") : status === 429 ? t("too_many") : errorText(e);
    } finally {
      busy = false;
    }
  }

  // The secret of a pairing link is in the fragment: it reaches no log, and it
  // leaves the address bar at once.
  const secret = new URLSearchParams(location.hash.slice(1)).get("c");
  if (secret) {
    history.replaceState(null, "", location.pathname);
    void connect(secret);
  }
</script>

<Page title={t("title")}>
  <p class="muted">{t("help")}</p>
  <form
    class="stack"
    onsubmit={(e) => {
      e.preventDefault();
      void connect(code);
    }}
  >
    <Input label={t("code")} bind:value={code} {error} mono autocomplete="off" required />
    <Button type="submit" variant="primary" {busy}>{t("connect")}</Button>
  </form>
</Page>
