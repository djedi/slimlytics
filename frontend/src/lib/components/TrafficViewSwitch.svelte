<script lang="ts">
  import { TRAFFIC_VIEWS, type TrafficView } from '#lib/traffic-view.ts';

  let { value, onchange }: { value: TrafficView; onchange: (view: TrafficView) => void } = $props();
  const name = `traffic-view-${Math.random().toString(36).slice(2)}`;
</script>

<fieldset class="traffic-view" class:widened={value !== 'human'}>
  <legend class="visually-hidden">Traffic shown</legend>
  {#each TRAFFIC_VIEWS as option (option.value)}
    <label title={option.label}>
      <input
        type="radio"
        {name}
        value={option.value}
        checked={value === option.value}
        onchange={() => onchange(option.value)}
      /><span class="long">{option.label}</span><span class="short" aria-hidden="true">{option.short}</span>
    </label>
  {/each}
</fieldset>

<style>
  .traffic-view {
    display: flex;
    align-items: stretch;
    height: 38px;
    margin: 0;
    padding: 3px;
    gap: 2px;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: var(--surface);
    min-inline-size: 0;
  }
  .traffic-view.widened {
    border-color: var(--warning, #d58b16);
  }
  .visually-hidden {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }
  label {
    position: relative;
    display: flex;
    align-items: center;
    padding: 0 9px;
    border-radius: 6px;
    font-size: 11px;
    color: var(--muted);
    cursor: pointer;
    white-space: nowrap;
  }
  input {
    position: absolute;
    inset: 0;
    margin: 0;
    opacity: 0;
    cursor: pointer;
  }
  label:has(input:checked) {
    background: var(--surface-2);
    color: var(--text);
    font-weight: 700;
  }
  .widened label:has(input:checked) {
    background: color-mix(in srgb, var(--warning, #d58b16) 16%, var(--surface));
  }
  label:has(input:focus-visible) {
    outline: 2px solid var(--accent);
    outline-offset: 1px;
  }
  .short {
    display: none;
  }
  @media (max-width: 1150px) {
    /* Still the accessible name; only the visible text shortens. */
    .long {
      position: absolute;
      width: 1px;
      height: 1px;
      overflow: hidden;
      clip-path: inset(50%);
      white-space: nowrap;
    }
    .short {
      display: inline;
    }
  }
</style>
