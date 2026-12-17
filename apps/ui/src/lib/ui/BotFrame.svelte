<script lang="ts">
  import type { Snippet } from "svelte";

  // A discreet frame around a bot's avatar.
  let { size = "md", children }: { size?: "xs" | "sm" | "md" | "lg"; children: Snippet } = $props();
</script>

<span class="bot-frame {size}">{@render children()}</span>

<style>
  .bot-frame {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    flex-shrink: 0;
    width: var(--frame-md);
    height: var(--frame-md);
    border-radius: var(--radius-xs);
    background: var(--surface-1);
    border: 1px solid var(--border);
  }
  .xs {
    width: var(--frame-xs);
    height: var(--frame-xs);
  }
  .sm {
    width: var(--frame-sm);
    height: var(--frame-sm);
  }
  .lg {
    width: var(--frame-lg);
    height: var(--frame-lg);
    border-radius: var(--radius-sm);
  }
</style>
