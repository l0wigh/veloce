<script lang="ts">
  // The ribbon V. Colors come from the --logo-* tokens (the mint diamond differs in light).
  let { size = 24, label, theme }: { size?: number; label?: string; theme?: "dark" | "light" } = $props();
  // A preview of the other theme: the mint diamond is the only color that differs.
  const diamond = $derived(theme === "light" ? "#6ee7b7" : theme === "dark" ? "#99f6d0" : "var(--logo-diamond)");
</script>

<svg
  width={size}
  height={size}
  viewBox="0 0 100 100"
  fill="none"
  role={label ? "img" : undefined}
  aria-label={label}
  aria-hidden={label ? undefined : "true"}
>
  <path d="M 8 15 L 35 15 L 38.6 17.5 L 50 36.5 L 44.6 45.5 L 31.7 24.17 L 27.5 24.17 L 50 61.67 L 43 73.33 Z" fill="var(--logo-1)" />
  <path d="M 92 15 L 65 15 L 61.4 17.5 L 44.6 45.5 L 55.5 45.5 L 68.3 24.17 L 72.5 24.17 L 50 61.67 L 57 73.33 Z" fill="var(--logo-2)" />
  <path d="M 50 36.5 L 55.5 45.5 L 44.6 45.5 Z" fill="var(--logo-fold)" />
  <path d="M 50 61.67 L 57 73.33 L 50 85 L 43 73.33 Z" fill={diamond} />
</svg>

<style>
  svg {
    display: block;
    flex-shrink: 0;
  }
</style>
