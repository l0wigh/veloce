<script lang="ts">
  import { t } from "./lib/shell/messages";
  import Shell from "./lib/shell/Shell.svelte";
  import { prefs, session } from "./lib/stores";
  import ConfirmHost from "./lib/ui/ConfirmHost.svelte";
  import Spinner from "./lib/ui/Spinner.svelte";
  import { t as ui } from "./lib/ui/messages";
  import Toasts from "./lib/ui/Toasts.svelte";
  import Pair from "./routes/pair/Pair.svelte";

  $effect(() => {
    document.documentElement.lang = prefs.locale;
  });

  $effect(() => {
    // Zero durations in tokens.css, no animation in app.css.
    if (prefs.noMotion) document.documentElement.dataset.motion = "reduced";
    else delete document.documentElement.dataset.motion;
  });

  $effect(() => {
    const light = matchMedia("(prefers-color-scheme: light)");
    const paint = () => {
      const system = light.matches ? "daylight" : "nocturne";
      document.documentElement.dataset.theme = prefs.theme === "system" ? system : prefs.theme;
      const color = getComputedStyle(document.documentElement).getPropertyValue("--shell-bg");
      document.querySelector('meta[name="theme-color"]')?.setAttribute("content", color.trim());
    };
    paint();
    light.addEventListener("change", paint);
    return () => light.removeEventListener("change", paint);
  });
</script>

<!-- Without a paired device, there is only the pairing screen. -->
{#if session.auth === "paired"}
  <Shell />
{:else if session.auth === "anonymous"}
  <Pair />
{:else}
  <div class="waiting">
    <Spinner size={32} label={ui("loading")} />
    {#if session.auth === "unreachable"}<p class="muted">{t("unreachable")}</p>{/if}
  </div>
{/if}

<ConfirmHost />
<Toasts />

<style>
  .waiting {
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: var(--v-space-4);
    height: 100dvh;
    padding: var(--v-space-4);
    text-align: center;
  }
</style>
