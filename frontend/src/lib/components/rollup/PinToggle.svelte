<script lang="ts">
  import { Pin } from '@lucide/svelte';

  let { name, pinned, disabled, ontoggle }: { name: string; disabled: boolean; pinned: boolean; ontoggle: () => void } = $props();
</script>

<!-- Sits beside the card link (a button cannot be nested inside the card's anchor). -->
<button
  type="button"
  {disabled}
  class="pin-toggle"
  class:pinned
  aria-pressed={pinned}
  aria-label={pinned ? `Unpin ${name}` : `Pin ${name}`}
  title={pinned ? 'Unpin' : 'Pin to top'}
  onclick={ontoggle}
>
  <Pin size={14} aria-hidden="true" fill={pinned ? 'currentColor' : 'none'} />
</button>
