<script lang="ts">
  import { MediaQuery } from "svelte/reactivity";
  import { router } from "../../lib/router/router.svelte";
  import { Icon, ListRow, Page } from "../../lib/ui";
  import { categories } from "./categories";
  import { t } from "./messages";

  // A wide screen has the categories beside each of them (SettingsNav): it
  // opens the first one. This list is for phones.
  const wide = new MediaQuery("min-width: 800px");
  $effect(() => {
    if (wide.current) router.navigate(categories[0].href, { replace: true });
  });
</script>

<Page title={t("title")}>
  <ul class="categories">
    {#each categories as category (category.href)}
      <ListRow href={category.href}>
        {#snippet leading()}
          <span class="icon"><Icon name={category.icon} /></span>
        {/snippet}
        <strong>{t(category.title)}</strong>
        <span class="description">{t(category.description)}</span>
        {#snippet trailing()}<Icon name="chevron" />{/snippet}
      </ListRow>
    {/each}
  </ul>
</Page>

<style>
  .categories {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--space-2);
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .icon {
    display: inline-flex;
    flex-shrink: 0;
    align-items: center;
    justify-content: center;
    width: var(--frame-md);
    height: var(--frame-md);
    color: var(--text-2);
  }
  strong {
    font-size: var(--text-md);
    font-weight: 600;
  }
  .description {
    color: var(--text-2);
    font-size: var(--text-xs);
    line-height: 1.4;
  }
</style>
