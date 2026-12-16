<script lang="ts">
  let { size = 20, label }: { size?: number; label?: string } = $props();
</script>

<span
  class="spinner"
  style:width="{size}px"
  style:height="{size}px"
  role={label ? "status" : undefined}
  aria-label={label}
></span>

<style>
  .spinner {
    display: inline-block;
    flex-shrink: 0;
    border: 2px solid var(--v-border-strong);
    border-top-color: currentColor;
    border-radius: 50%;
    animation: spin 0.8s linear infinite;
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
</style>
