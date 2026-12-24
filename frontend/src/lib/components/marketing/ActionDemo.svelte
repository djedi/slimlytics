<script lang="ts">
  import AttentionPanel from '#lib/components/rollup/AttentionPanel.svelte';
  import type { AttentionDays, AttentionFinding, AttentionKind, AttentionSort } from '#lib/attention.ts';
  import { demoAttention, demoHandoff } from '#lib/marketing/demo-portfolio.ts';
  import CodeBlock from './CodeBlock.svelte';

  // The dashboard's own panel, answered from the sample portfolio instead of the API.
  let days = $state<AttentionDays>(7);
  let kind = $state<AttentionKind>('organicDecline');
  const selected = $derived(demoAttention(days, 'priority').findings.find((finding) => finding.kind === kind)!);
  const handoff = $derived(demoHandoff(selected));

  async function load(nextDays: AttentionDays, sort: AttentionSort) {
    days = nextDays;
    return demoAttention(nextDays, sort);
  }
</script>

<div class="action-demo">
  <AttentionPanel {load}>
    {#snippet action(finding: AttentionFinding)}
      <button
        type="button"
        class="secondary"
        aria-pressed={finding.kind === kind}
        aria-controls="demo-handoff"
        data-slimlytics-cta={`demo_handoff_${finding.kind}`}
        onclick={() => (kind = finding.kind)}
      >
        Hand to an agent<span class="sr-only">: {finding.title}</span>
      </button>
    {/snippet}
  </AttentionPanel>

  <section id="demo-handoff" class="handoff" aria-labelledby="demo-handoff-title">
    <h3 id="demo-handoff-title">Agent handoff</h3>
    <p role="status"><strong>{selected.siteName}</strong>: {selected.title}</p>
    <CodeBlock code={handoff.prompt} label="agent prompt" lang="prompt" />
    <p class="tools-label" id="demo-tools">Read-only tools it uses</p>
    <ul aria-labelledby="demo-tools">
      {#each handoff.tools as tool (tool)}<li><code>{tool}</code></li>{/each}
    </ul>
    <p class="note">
      This demo doesn’t run an agent, and the prompt names a sample finding. Once Claude Code, Codex
      or Hermes is connected to your workspace, swap in one of your own.
    </p>
  </section>
</div>

<style>
  .action-demo { display: grid; grid-template-columns: minmax(0, 1.1fr) minmax(0, 0.9fr); gap: 24px; align-items: start; }
  .action-demo :global(.attention) { margin: 0; background: var(--m-surface); }
  .action-demo :global(.attention select) { min-height: 44px; padding: 0 8px; border: 1px solid var(--m-muted); border-radius: 8px; background: var(--m-surface); color: var(--m-text); }
  .secondary { min-height: 44px; margin-top: 6px; }
  .secondary[aria-pressed='true'] { border-color: var(--m-accent); color: var(--m-accent); background: var(--m-accent-soft); }
  .handoff { min-width: 0; padding: 16px 18px; border: 1px solid var(--m-line); border-radius: 12px; background: var(--m-surface); }
  .handoff h3 { margin: 0; }
  .handoff p { margin: 8px 0 14px; }
  .handoff :global(pre) { white-space: pre-wrap; overflow-wrap: anywhere; }
  .handoff .tools-label { margin: 0 0 6px; font-weight: 600; }
  ul { list-style: none; display: flex; flex-wrap: wrap; gap: 8px; margin: 0; padding: 0; }
  li code { display: block; padding: 4px 10px; border-radius: 8px; background: var(--m-surface-2); font: 13px / 1.6 var(--m-mono); }
  .handoff .note { margin: 14px 0 0; color: var(--m-muted); font-size: 14px; }
  @media (max-width: 900px) { .action-demo { grid-template-columns: minmax(0, 1fr); } }
</style>
