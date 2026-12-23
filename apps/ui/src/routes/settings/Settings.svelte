<script lang="ts">
  import { Icon, ListRow, Page, PixelIcon } from "../../lib/ui";
  import { t } from "./messages";

  // The order is the order of the settings, from how Veloce looks to the app itself.
  const categories = [
    { href: "/settings/appearance", title: "appearance", description: "appearance_help", icon: "skill" },
    { href: "/settings/providers", title: "providers", description: "providers_help", icon: "bots" },
    { href: "/settings/mcp", title: "mcp", description: "mcp_help", icon: "tool-external" },
    { href: "/settings/usage", title: "usage", description: "usage_help", icon: "overview" },
    { href: "/settings/limits", title: "limits", description: "limits_help", icon: "goal" },
    { href: "/settings/devices", title: "devices", description: "devices_help", icon: "memory" },
    { href: "/settings/application", title: "application", description: "application_help", icon: "upgrade" },
  ] as const;
</script>

<Page title={t("title")}>
  <ul class="categories">
    {#each categories as category (category.href)}
      <ListRow href={category.href}>
        {#snippet leading()}
          <span class="icon"><PixelIcon name={category.icon} /></span>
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
    gap: var(--space-3);
    margin: 0;
    padding: 0;
    list-style: none;
  }
  @media (min-width: 800px) {
    .categories {
      grid-template-columns: repeat(2, minmax(0, 1fr));
    }
  }
  .icon {
    display: inline-flex;
    flex-shrink: 0;
    align-items: center;
    justify-content: center;
    width: var(--frame-md);
    height: var(--frame-md);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--surface-2);
    color: var(--accent-text);
  }
  strong {
    font-size: var(--text-md);
  }
  .description {
    color: var(--text-2);
    font-size: var(--text-sm);
    line-height: 1.4;
  }
</style>
