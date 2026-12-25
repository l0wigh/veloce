<script lang="ts">
  import { router } from "../../lib/router/router.svelte";
  import { Icon } from "../../lib/ui";
  import { categories } from "./categories";
  import { t } from "./messages";

  // The categories beside a settings screen. A phone has the list of `/settings` instead.
</script>

<nav aria-label={t("nav")}>
  {#each categories as category (category.href)}
    <a
      href={category.href}
      onclick={router.follow}
      aria-current={router.path === category.href ? "page" : undefined}
    >
      <Icon name={category.icon} />
      <span>{t(category.title)}</span>
    </a>
  {/each}
</nav>

<style>
  nav {
    position: sticky;
    top: 0;
    display: flex;
    flex: none;
    flex-direction: column;
    gap: var(--space-hair);
    width: 200px;
  }
  @media (max-width: 799px) {
    nav {
      display: none;
    }
  }
  a {
    display: flex;
    align-items: center;
    gap: 9px;
    min-height: var(--key-height);
    padding: 5px 9px;
    border-radius: var(--radius-sm);
    color: var(--text-2);
    font-size: var(--text-sm);
    font-weight: 500;
    line-height: 1.3;
    text-decoration: none;
  }
  /* A tablet is wider than a phone, and has no mouse. */
  @media (pointer: coarse) {
    a {
      min-height: var(--touch-target);
    }
  }
  span {
    min-width: 0;
  }
  @media (hover: hover) and (pointer: fine) {
    a:hover {
      background: var(--surface-hover);
      color: var(--text-1);
    }
  }
  a[aria-current] {
    background: var(--accent-soft);
    color: var(--accent-text);
  }
</style>
