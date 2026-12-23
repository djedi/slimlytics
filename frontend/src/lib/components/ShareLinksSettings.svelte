<script lang="ts">
  import type { ApiClient } from '#lib/api.ts';
  import { allowedMetrics, type BrandChoice } from '#lib/branding.ts';
  import {
    BADGE_METRICS,
    SHARE_KINDS,
    SHARE_METRICS,
    SHARE_RANGES,
    badgeSnippets,
    badgeUrl,
    embedSnippet,
    shareUrl,
    statusLabel,
    type BadgePrecision,
    type ShareKind,
    type ShareLink,
    type ShareMetric
  } from '#lib/shares.ts';

  let {
    siteId,
    canManage,
    api,
    origin,
    apiBase = '/api',
    brands = []
  }: {
    siteId: string;
    canManage: boolean;
    api: ApiClient;
    origin: string;
    apiBase?: string;
    /** Branded portfolios of the caller that contain this site. */
    brands?: BrandChoice[];
  } = $props();

  let links = $state<ShareLink[]>([]);
  let loading = $state(false);
  let error = $state('');
  let busy = $state(false);
  let created = $state<ShareLink | null>(null);

  let kind = $state<ShareKind>('public');
  let label = $state('');
  let metrics = $state<ShareMetric[]>(['visitors', 'pageViews', 'trend']);
  let rangeDays = $state(28);
  let password = $state('');
  let expires = $state('');
  let attribution = $state(true);
  let badgeMetric = $state<ShareMetric>('visitors');
  let precision = $state<BadgePrecision>('milestone');
  let copied = $state('');
  let brandId = $state('');
  const isBadge = $derived(kind === 'badge');
  const allowed = $derived.by(() => {
    const brand = brands.find((b) => b.id === brandId);
    return brand ? allowedMetrics(brand.template) : null;
  });
  // Choices outside the client template are dropped here, and refused by the server.
  const published = $derived(allowed ? metrics.filter((m) => allowed.includes(m)) : metrics);

  async function load() {
    loading = true;
    error = '';
    try {
      links = (await api.shareLinks(siteId)).shares;
    } catch (cause) {
      error = cause instanceof Error ? cause.message : 'Could not load share links.';
    } finally {
      loading = false;
    }
  }

  $effect(() => {
    if (canManage && siteId) void load();
  });

  function toggle(metric: ShareMetric, on: boolean) {
    metrics = on ? [...new Set([...metrics, metric])] : metrics.filter((m) => m !== metric);
  }

  async function create(event: SubmitEvent) {
    event.preventDefault();
    busy = true;
    error = '';
    created = null;
    copied = '';
    try {
      // End of the chosen day in the viewer's zone.
      const expiresAt = expires ? new Date(`${expires}T23:59:59`).toISOString() : null;
      const link = await api.createShareLink(
        siteId,
        isBadge
          ? { kind, label: label.trim() || undefined, metrics: [badgeMetric], rangeDays, precision, attribution, expiresAt }
          : { kind, label: label.trim() || undefined, metrics: published, rangeDays, password: password || undefined, expiresAt, attribution, portfolioId: brandId || undefined }
      );
      created = link;
      password = '';
      links = [link, ...links];
    } catch (cause) {
      error = cause instanceof Error ? cause.message : 'Could not create the link.';
    } finally {
      busy = false;
    }
  }

  async function revoke(link: ShareLink) {
    if (!window.confirm(`Revoke “${link.label}”? Anyone using it loses access immediately. This cannot be undone.`)) return;
    error = '';
    try {
      const updated = await api.revokeShareLink(siteId, link.id);
      links = links.map((item) => (item.id === link.id ? { ...item, ...updated } : item));
      if (created?.id === link.id) created = null;
    } catch (cause) {
      error = cause instanceof Error ? cause.message : 'Could not revoke the link.';
    }
  }

  const metricLabel = (key: ShareMetric) => SHARE_METRICS.find((m) => m.key === key)?.label ?? key;
  const kindLabel = (key: ShareKind) => SHARE_KINDS.find((k) => k.key === key)?.label ?? key;
  const createdUrl = $derived(
    created?.token
      ? created.kind === 'badge'
        ? badgeUrl(origin, apiBase, created.token)
        : shareUrl(origin, created.kind, created.token)
      : ''
  );
  const snippets = $derived(
    created?.kind === 'badge' && created.token ? badgeSnippets(origin, apiBase, created.token, created.label, created.attribution) : null
  );

  async function copy(what: 'html' | 'markdown') {
    if (!snippets) return;
    try {
      await navigator.clipboard.writeText(snippets[what]);
      copied = what;
    } catch {
      error = 'Copy failed. Select the code and copy it manually.';
    }
  }
</script>

<section class="panel settings-card share-links" aria-labelledby="share-links-title">
  <p class="eyebrow">Sharing</p>
  <h2 id="share-links-title">Read-only dashboards and embeds</h2>
  <p class="muted">
    Publish chosen aggregate numbers for a fixed date range. Visitor lists, events, exports, the live view and keys are never shared.
    Revoke a link at any time; it stops working immediately.
  </p>

  {#if !canManage}
    <p class="muted">Only the site's owners and admins can publish or revoke share links.</p>
  {:else}
    <form onsubmit={create}>
      <div class="row">
        <label>
          <span>Link type</span>
          <select bind:value={kind} disabled={busy}>
            {#each SHARE_KINDS as option (option.key)}<option value={option.key}>{option.label}</option>{/each}
          </select>
        </label>
        <label>
          <span>Name</span>
          <input bind:value={label} maxlength="80" placeholder={kindLabel(kind)} disabled={busy} />
        </label>
        <label>
          <span>Date range</span>
          <select bind:value={rangeDays} disabled={busy}>
            {#each SHARE_RANGES as days (days)}<option value={days}>Last {days} days</option>{/each}
          </select>
        </label>
      </div>
      <p class="muted hint">{SHARE_KINDS.find((k) => k.key === kind)?.hint}</p>
      {#if isBadge}
        <p class="muted hint">The badge shows one total for the chosen range and nothing else: no site name, domain, pages or other data. The name is printed on the badge.</p>
        <fieldset>
          <legend>Badge total</legend>
          {#each BADGE_METRICS as metric (metric.key)}
            <label class="check">
              <input type="radio" name="badge-metric" value={metric.key} bind:group={badgeMetric} disabled={busy} />
              {metric.label}
            </label>
          {/each}
        </fieldset>
        <fieldset>
          <legend>Precision</legend>
          <label class="check">
            <input type="radio" name="badge-precision" value="milestone" bind:group={precision} disabled={busy} />
            Show milestone only (e.g. “10K+”)
          </label>
          <label class="check">
            <input type="radio" name="badge-precision" value="exact" bind:group={precision} disabled={busy} />
            Show the exact total (e.g. “12,345”)
          </label>
        </fieldset>
        <label>
          <span>Expires (optional)</span>
          <input type="date" bind:value={expires} disabled={busy} />
        </label>
      {:else}
        <p class="muted hint">Counts include a comparison with the previous period. Charts and tables include both visitors and views. Review page paths and campaign names for sensitive information before sharing.</p>
        {#if brands.length}
          <label>
            <span>Client branding</span>
            <select bind:value={brandId} disabled={busy}>
              <option value="">None</option>
              {#each brands as option (option.id)}<option value={option.id}>{option.displayName} ({option.portfolioName})</option>{/each}
            </select>
          </label>
          {#if allowed}<p class="muted hint">This client’s template limits what the link may show. The branding also decides whether Slimlytics is mentioned.</p>{/if}
        {/if}
        <fieldset>
          <legend>Metrics</legend>
          {#each SHARE_METRICS as metric (metric.key)}
            <label class="check">
              <input
                type="checkbox"
                checked={published.includes(metric.key)}
                onchange={(event) => toggle(metric.key, event.currentTarget.checked)}
                disabled={busy || (allowed !== null && !allowed.includes(metric.key))}
              />
              {metric.label}
            </label>
          {/each}
        </fieldset>
        <div class="row">
          <label>
            <span>Password (optional, 8+ characters)</span>
            <input type="password" bind:value={password} minlength="8" maxlength="200" autocomplete="new-password" disabled={busy} />
          </label>
          <label>
            <span>Expires (optional)</span>
            <input type="date" bind:value={expires} disabled={busy} />
          </label>
        </div>
      {/if}
      <label class="check">
        <input type="checkbox" bind:checked={attribution} disabled={busy} />
        Show “Powered by Slimlytics”
      </label>
      <button class="primary" type="submit" disabled={loading || busy || (!isBadge && published.length === 0)}>
        {busy ? 'Creating…' : isBadge ? 'Create badge' : 'Create link'}
      </button>
    </form>

    {#if error}<div class="alert" role="alert">{error}</div>{/if}

    {#if created && createdUrl}
      <div class="success-message created" role="status">
        <p><strong>Copy it now:</strong> this is the only time this link is shown.</p>
        <code class="url">{createdUrl}</code>
        {#if snippets}
          <img class="badge-preview" src={createdUrl} alt={`${created.label} traffic milestone badge`} height="20" referrerpolicy="no-referrer" />
          <label>
            <span>HTML embed code</span>
            <textarea readonly rows="3">{snippets.html}</textarea>
          </label>
          <button type="button" onclick={() => void copy('html')}>Copy HTML</button>
          <label>
            <span>Markdown (README)</span>
            <textarea readonly rows="2">{snippets.markdown}</textarea>
          </label>
          <button type="button" onclick={() => void copy('markdown')}>Copy Markdown</button>
          {#if copied}<span class="muted" aria-live="polite">Copied</span>{/if}
        {:else if created.kind === 'embed' && created.token}
          <label>
            <span>Embed code</span>
            <textarea readonly rows="3">{embedSnippet(origin, created.token, created.label)}</textarea>
          </label>
        {/if}
      </div>
    {/if}

    {#if loading}
      <p class="muted">Loading share links…</p>
    {:else if links.length === 0}
      <p class="muted">No share links yet.</p>
    {:else}
      <ul class="links">
        {#each links as link (link.id)}
          <li>
            <div>
              <strong>{link.label}</strong>
              <span class="muted">{kindLabel(link.kind)} · <code>{link.tokenHint}</code> · last {link.rangeDays} days</span>
              <span class="muted">
                {link.metrics.map(metricLabel).join(', ')}
                {#if link.kind === 'badge'} · {link.precision === 'exact' ? 'exact total' : 'milestone only'}{/if}
                {#if link.hasPassword} · password{/if}
                {#if link.expiresAt} · expires {new Date(link.expiresAt).toLocaleDateString()}{/if}
                {#if !link.attribution} · no attribution{/if}
                {#if link.branding} · {link.branding.active ? `branded as ${link.branding.name}` : 'branding inactive: this site is not in that portfolio'}{/if}
              </span>
            </div>
            <span class="status {link.status}">{statusLabel(link)}</span>
            {#if link.status !== 'revoked'}
              <button type="button" aria-label={`Revoke ${link.label}`} onclick={() => void revoke(link)}>Revoke</button>
            {/if}
          </li>
        {/each}
      </ul>
    {/if}
  {/if}
</section>

<style>
  .share-links,
  .share-links form {
    display: grid;
    gap: 12px;
    align-content: start;
  }
  .share-links .eyebrow,
  .share-links h2,
  .share-links p {
    margin: 0;
  }
  .row {
    display: grid;
    gap: 12px;
    grid-template-columns: repeat(auto-fit, minmax(160px, 1fr));
  }
  label {
    display: grid;
    gap: 6px;
    font-size: 11px;
    font-weight: 700;
  }
  label.check {
    display: inline-flex;
    gap: 6px;
    align-items: center;
    font-weight: 500;
    font-size: 13px;
    margin-right: 12px;
  }
  fieldset {
    border: 1px solid var(--line, #ddd);
    border-radius: 8px;
    padding: 8px 12px;
  }
  .hint {
    font-size: 12px;
  }
  .created {
    display: grid;
    gap: 8px;
  }
  .url {
    word-break: break-all;
  }
  .badge-preview {
    justify-self: start;
  }
  .links {
    list-style: none;
    padding: 0;
    margin: 0;
    display: grid;
    gap: 8px;
  }
  .links li {
    display: grid;
    grid-template-columns: 1fr auto auto;
    gap: 12px;
    align-items: center;
  }
  .links li div {
    display: grid;
    gap: 2px;
  }
  .status.revoked,
  .status.expired {
    opacity: 0.6;
  }
</style>
