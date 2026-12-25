<script lang="ts">
  import type { Item } from "../../../lib/stores/transcript";

  // Mounted by Chat.svelte only while it is open: a column on a wide screen, a sheet on a phone.
  let { id, items }: { id: string; items: Item[] } = $props();
</script>

<aside data-conversation={id} data-items={items.length}></aside>
