<script lang="ts">
  import type { FsListing } from "../../lib/proto/FsListing";
  import { client, session } from "../../lib/stores";
  import { Button, errorText, Icon, Input } from "../../lib/ui";
  import { folderName } from "./format";
  import { t } from "./messages";

  /** `path` empty: the default folder. */
  let { path = $bindable("") }: { path?: string } = $props();

  let open = $state(false);
  let listing = $state.raw<FsListing | null>(null);
  let error = $state("");
  let latest = 0;

  const fallback = $derived(session.info?.default_folder ?? "");
  const chosen = $derived(path.trim() && path.trim() !== fallback ? path.trim() : "");

  async function browse(to?: string) {
    if (!session.can("fs.list")) return;
    const request = ++latest;
    error = "";
    try {
      const found = await client.call("fs.list", to ? { path: to } : {});
      if (request !== latest) return;
      listing = found;
      // At the start, keep "default" rather than spelling it out.
      if (to) path = found.path;
    } catch (e) {
      if (request !== latest) return;
      listing = null;
      error = errorText(e);
    }
  }

  function change() {
    open = true;
    void browse(chosen || undefined);
  }

  function reset() {
    path = "";
    void browse();
  }
</script>

<section class="stack">
  <div>
    <h2>{t("folder")}</h2>
    <p class="muted small">{t("folder_hint")}</p>
  </div>
  <div class="current">
    <Icon name="folder" />
    <span class="name" title={chosen || fallback}>
      {#if chosen}
        {folderName(chosen)}
      {:else}
        {t("default_folder")}{fallback ? ` (${folderName(fallback)})` : ""}
      {/if}
    </span>
    {#if !open}
      <Button small onclick={change}>{t("change")}</Button>
    {/if}
  </div>

  {#if open}
    <div class="path">
      <Input
        label={t("path")}
        bind:value={path}
        placeholder={fallback}
        {error}
        mono
        autocapitalize="off"
        autocomplete="off"
        spellcheck={false}
        onkeydown={(e: KeyboardEvent) => {
          if (e.key !== "Enter") return;
          e.preventDefault();
          void browse(path.trim() || undefined);
        }}
      />
      {#if session.can("fs.list")}
        <Button onclick={() => void browse(path.trim() || undefined)}>{t("go")}</Button>
      {/if}
    </div>
    <p class="muted small">{t("path_hint")}</p>

    {#if listing}
      <p class="muted mono small where">{listing.path}</p>
      <ul aria-label={t("folders")}>
        {#if listing.parent !== null}
          <li>
            <button type="button" onclick={() => void browse(listing?.parent ?? undefined)}>
              <Icon name="back" />{t("up")}
            </button>
          </li>
        {/if}
        {#each listing.entries as entry (entry.path)}
          <li>
            <button type="button" onclick={() => void browse(entry.path)}>
              <Icon name="folder" />{entry.name}
            </button>
          </li>
        {:else}
          <li class="muted none">{t("no_subfolder")}</li>
        {/each}
      </ul>
    {/if}

    {#if chosen}
      <div><Button small onclick={reset}>{t("use_default")}</Button></div>
    {/if}
  {/if}
</section>

<style>
  h2 {
    font-size: var(--text-sm);
    font-weight: 600;
    letter-spacing: normal;
  }
  .small {
    font-size: var(--text-xs);
  }
  .current {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    min-height: var(--touch);
    padding: 0 6px 0 var(--space-3);
    border: var(--hairline) solid var(--border);
    border-radius: var(--radius-sm);
    font-size: var(--text-sm);
  }
  .name {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .path {
    display: flex;
    align-items: flex-end;
    gap: var(--space-2);
  }
  /* As high as the field beside it. */
  .path > :global(.key) {
    min-height: var(--touch);
  }
  .where {
    overflow-wrap: anywhere;
  }
  ul {
    max-height: var(--list-max-height);
    margin: 0;
    padding: 0;
    overflow-y: auto;
    border: var(--hairline) solid var(--border);
    border-radius: var(--radius-sm);
    list-style: none;
  }
  li + li {
    border-top: var(--hairline) solid var(--border);
  }
  li button {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    width: 100%;
    min-height: var(--touch);
    padding: 0 var(--space-3);
    border: 0;
    background: none;
    font-size: var(--text-sm);
    text-align: left;
    cursor: pointer;
    overflow-wrap: anywhere;
  }
  /* Inside: the list clips what goes past its edge. */
  li button:focus-visible {
    outline-offset: calc(-1 * var(--focus-width));
  }
  @media (hover: hover) and (pointer: fine) {
    li button:hover {
      background: var(--surface-hover);
    }
  }
  .none {
    padding: 10px var(--space-3);
    font-size: var(--text-sm);
  }
</style>
