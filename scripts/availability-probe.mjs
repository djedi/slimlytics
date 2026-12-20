#!/usr/bin/env node
// External synthetic availability probe for a Slimlytics deployment. Dependency-free (Node >= 20),
// meant to run from a host or scheduler that does NOT share fate with the app (cron, systemd timer,
// a separate CI schedule). Each run is independent; consecutive-failure counts persist in a small
// JSON state file. See docs/MONITORING.md.
//
//   node scripts/availability-probe.mjs           one probe run (exit 0 healthy, 1 failing, 2 config)
//   node scripts/availability-probe.mjs --drill   self-contained failure drill against a local fake
//
// It never writes analytics data: ingestion is checked with the read-only GET /api/collect/{key}
// handshake, and freshness reads the last acceptance through a read-only API token.
import { createServer } from 'node:http';
import { mkdtemp, readFile, rm, writeFile, rename } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { randomBytes, randomUUID } from 'node:crypto';
import { fileURLToPath } from 'node:url';

const COMPONENTS = ['frontend', 'api', 'ingestion', 'freshness'];
const LOOPBACK = new Set(['localhost', '127.0.0.1', '[::1]']);

function positiveInt(env, name, fallback) {
  const raw = env[name];
  if (raw === undefined || raw === '') return fallback;
  const n = Number(raw);
  if (!Number.isSafeInteger(n) || n > 2147483647 || n < 1) throw new Error(`${name} must be a positive integer`);
  return n;
}

export function loadConfig(env = process.env) {
  const rawBase = (env.PROBE_BASE_URL || '').trim();
  if (!rawBase) throw new Error('PROBE_BASE_URL is required (origin of the deployment)');
  function destination(value, name, hook = false) {
    const u = new URL(value);
    if (u.protocol !== 'https:' && !(u.protocol === 'http:' && LOOPBACK.has(u.hostname))) {
      throw new Error(`${name} must use HTTPS (plain HTTP only on loopback)`);
    }
    if (u.username || u.password || u.hash || (!hook && (u.pathname !== '/' || u.search))) throw new Error(`Invalid ${name}`);
    return hook ? u.href : u.origin;
  }
  const base = destination(rawBase, 'PROBE_BASE_URL');
  const webhook = env.PROBE_ALERT_WEBHOOK ? destination(env.PROBE_ALERT_WEBHOOK, 'PROBE_ALERT_WEBHOOK', true) : '';
  if (webhook && !env.PROBE_STATE_FILE) throw new Error('PROBE_STATE_FILE required for alerts');
  const token = env.PROBE_API_TOKEN || '';
  const siteId = env.PROBE_SITE_ID || '';
  if (siteId && !token) throw new Error('PROBE_API_TOKEN required with PROBE_SITE_ID');
  if (token && !siteId) throw new Error('PROBE_SITE_ID is required with PROBE_API_TOKEN');
  return {
    base,
    apiBase: destination(env.PROBE_API_BASE_URL || base, 'PROBE_API_BASE_URL'),
    writeKey: env.PROBE_WRITE_KEY || '',
    siteId,
    token,
    timeoutMs: positiveInt(env, 'PROBE_TIMEOUT_MS', 10_000),
    staleMinutes: positiveInt(env, 'PROBE_STALE_MINUTES', 60),
    threshold: positiveInt(env, 'PROBE_FAILURE_THRESHOLD', 3),
    stateFile: env.PROBE_STATE_FILE || '',
    webhook
  };
}

async function request(url, { timeoutMs, headers = {}, method = 'GET', body } = {}) {
  try {
    const res = await fetch(url, {
      method, body, redirect: 'error',
      headers: { 'user-agent': 'slimlytics-availability-probe/1', ...headers },
      signal: AbortSignal.timeout(timeoutMs)
    });
    const text = await res.text();
    return { status: res.status, text, contentType: res.headers.get('content-type') || '' };
  } catch (err) {
    const timedOut = err?.name === 'TimeoutError' || err?.name === 'AbortError';
    return { error: timedOut ? `timed out after ${timeoutMs}ms` : `unreachable (${err?.cause?.code || err?.name || 'error'})` };
  }
}

const fail = (component, detail) => ({ component, ok: false, detail });
const pass = (component, detail) => ({ component, ok: true, detail });

function payload(r) {
  try { return JSON.parse(r.text); } catch { return null; }
}

async function checkFrontend(c) {
  const r = await request(`${c.base}/app`, c);
  if (r.error) return fail('frontend', `/app ${r.error}`);
  if (r.status !== 200) return fail('frontend', `/app returned ${r.status}`);
  if (!/^text\/html\b/i.test(r.contentType) || !r.text.includes('data-sveltekit-preload-data')) {
    return fail('frontend', '/app did not serve the dashboard shell');
  }
  return pass('frontend', 'dashboard shell served');
}

async function checkApi(c) {
  for (const path of ['/health', '/ready']) {
    const r = await request(`${c.apiBase}${path}`, c);
    if (r.error) return fail('api', `${path} ${r.error}`);
    if (r.status !== 200) return fail('api', `${path} returned ${r.status}`);
    if (payload(r)?.status !== (path === '/health' ? 'ok' : 'ready')) return fail('api', `${path} invalid response`);
  }
  return pass('api', 'health and readiness (database) ok');
}

async function checkIngestion(c) {
  if (!c.writeKey) return { component: 'ingestion', ok: true, skipped: true, detail: 'skipped: PROBE_WRITE_KEY not set' };
  const r = await request(`${c.apiBase}/api/collect/${encodeURIComponent(c.writeKey)}`, c);
  if (r.error) return fail('ingestion', `collect endpoint ${r.error}`);
  if (r.status !== 200) return fail('ingestion', `collect endpoint returned ${r.status}`);
  if (payload(r)?.status !== 'ok') return fail('ingestion', 'invalid collect response');
  return pass('ingestion', 'collect endpoint accepts the probe write key');
}

async function checkFreshness(c, now = Date.now()) {
  if (!c.token) return { component: 'freshness', ok: true, skipped: true, detail: 'skipped: PROBE_API_TOKEN not set' };
  const r = await request(`${c.apiBase}/api/sites/${encodeURIComponent(c.siteId)}/collection-health`, {
    ...c, headers: { authorization: `Bearer ${c.token}`, accept: 'application/json' }
  });
  if (r.error) return fail('freshness', `collection health ${r.error}`);
  if (r.status !== 200) return fail('freshness', `collection health returned ${r.status}`);
  const accepted = payload(r)?.lastAcceptedAt;
  if (accepted === null) return fail('freshness', 'stale: no accepted events');
  const newest = Date.parse(accepted);
  if (!Number.isFinite(newest)) return fail('freshness', 'invalid collection health timestamp');
  const ageMin = Math.floor((now - newest) / 60_000);
  if (now - newest > c.staleMinutes * 60_000) return fail('freshness', `stale: last acceptance is ${ageMin} min old (limit ${c.staleMinutes})`);
  return pass('freshness', `last acceptance ${Math.max(ageMin, 0)} min old`);
}

export async function runChecks(config) {
  return Promise.all([checkFrontend(config), checkApi(config), checkIngestion(config), checkFreshness(config)]);
}

/** Pure alert state machine: alert once when a component reaches `threshold` consecutive
 *  failures, and send exactly one recovery when an alerted component passes again. */
export function evaluate(previous, results, threshold, at = new Date().toISOString()) {
  const components = { ...(previous?.components || {}) };
  const notifications = [];
  for (const r of results) {
    if (r.skipped) continue;
    const prev = components[r.component] || { failures: 0, alerting: false };
    if (r.ok) {
      if (prev.alerting) notifications.push({ kind: 'recovery', component: r.component, detail: r.detail, since: prev.since });
      components[r.component] = { failures: 0, alerting: false };
    } else {
      const failures = prev.failures + 1;
      const since = prev.since || at;
      const alerting = prev.alerting || failures >= threshold;
      if (alerting && !prev.alerting) notifications.push({ kind: 'failure', component: r.component, detail: r.detail, failures, since });
      components[r.component] = { failures, alerting, since };
    }
  }
  return { state: { components, checkedAt: at }, notifications };
}

export function formatNotification(n, base) {
  return n.kind === 'failure'
    ? `Slimlytics ${base}: FAILING ${n.component} — ${n.detail} (${n.failures} consecutive failures since ${n.since})`
    : `Slimlytics ${base}: RECOVERED ${n.component} — ${n.detail} (was failing since ${n.since})`;
}

async function readState(file) {
  if (!file) return {};
  try { return JSON.parse(await readFile(file, 'utf8')); } catch (err) {
    if (err.code === 'ENOENT') return {};
    throw new Error('Cannot read probe state');
  }
}

async function writeState(file, state) {
  if (!file) return;
  const tmp = join(dirname(file), `.probe-state-${process.pid}-${randomBytes(4).toString('hex')}`);
  await writeFile(tmp, JSON.stringify(state, null, 2), { mode: 0o600 });
  await rename(tmp, file);
}

export async function runProbe(env = process.env, log = console.log) {
  const config = loadConfig(env);
  const results = await runChecks(config);
  const { state, notifications } = evaluate(await readState(config.stateFile), results, config.threshold);
  for (const r of results) log(`${r.ok ? (r.skipped ? 'SKIP' : 'OK  ') : 'FAIL'} ${r.component}: ${r.detail}`);
  let deliveryFailed = false;
  for (const n of notifications) {
    const text = formatNotification(n, config.base);
    log(text);
    if (config.webhook) {
      const sent = await request(config.webhook, {
        timeoutMs: config.timeoutMs, method: 'POST',
        headers: { 'content-type': 'application/json' },
        body: JSON.stringify({ text, kind: n.kind, component: n.component })
      });
      if (sent.error || sent.status >= 300) {
        // Retry this transition on the next matching observation.
        state.components[n.component].alerting = n.kind === 'recovery';
        state.components[n.component].since = n.since;
        deliveryFailed = true;
        log(`WARN alert delivery failed: ${sent.error || sent.status}`);
      }
    }
  }
  await writeState(config.stateFile, state);
  return { exitCode: deliveryFailed ? 2 : results.some((r) => !r.ok) ? 1 : 0, results, notifications };
}

// --- Failure drill: breaks each component of a local fake deployment in turn and proves the
// probe alerts after the threshold and recovers. Touches no real deployment.
async function drill(log = console.log) {
  const writeKey = randomUUID();
  const siteId = randomUUID();
  const token = randomBytes(24).toString('hex');
  const broken = new Set();
  const server = createServer((req, res) => {
    const path = new URL(req.url, 'http://x').pathname;
    const json = (s, b) => { res.writeHead(s, { 'content-type': 'application/json' }); res.end(JSON.stringify(b)); };
    if (path === '/app') {
      res.writeHead(broken.has('frontend') ? 502 : 200, { 'content-type': 'text/html' });
      return res.end('<body data-sveltekit-preload-data="hover">');
    }
    if (path === '/health' || path === '/ready') return json(broken.has('api') ? 503 : 200, { status: path === '/ready' ? 'ready' : 'ok' });
    if (path === `/api/collect/${writeKey}`) return json(broken.has('ingestion') ? 404 : 200, { status: 'ok' });
    if (path === `/api/sites/${siteId}/collection-health` && req.headers.authorization === `Bearer ${token}`) {
      const age = broken.has('freshness') ? 24 * 3600_000 : 0;
      return json(200, { lastAcceptedAt: new Date(Date.now() - age).toISOString() });
    }
    json(404, {});
  });
  await new Promise((r) => server.listen(0, '127.0.0.1', r));
  const dir = await mkdtemp(join(tmpdir(), 'slimlytics-probe-drill-'));
  const env = {
    PROBE_BASE_URL: `http://127.0.0.1:${server.address().port}`, PROBE_WRITE_KEY: writeKey,
    PROBE_SITE_ID: siteId, PROBE_API_TOKEN: token, PROBE_TIMEOUT_MS: '2000',
    PROBE_FAILURE_THRESHOLD: '2', PROBE_STATE_FILE: join(dir, 'state.json')
  };
  const problems = [];
  try {
    for (const component of COMPONENTS) {
      log(`-- drill: breaking ${component}`);
      broken.add(component);
      const runs = [await runProbe(env, log), await runProbe(env, log)];
      const alerted = runs[1].notifications.some((n) => n.kind === 'failure' && n.component === component);
      const others = runs.flatMap((r) => r.results).filter((r) => r.component !== component && !r.ok);
      if (runs[0].notifications.length) problems.push(`${component}: alerted before threshold`);
      if (!alerted) problems.push(`${component}: no alert at threshold`);
      if (others.length) problems.push(`${component}: also failed ${others.map((o) => o.component).join(',')}`);
      broken.delete(component);
      const healed = await runProbe(env, log);
      if (!healed.notifications.some((n) => n.kind === 'recovery' && n.component === component)) problems.push(`${component}: no recovery`);
    }
  } finally {
    server.closeAllConnections();
    server.close();
    await rm(dir, { recursive: true, force: true });
  }
  if (problems.length) { log(`drill FAILED: ${problems.join('; ')}`); return 1; }
  log('drill passed: every component alerted at the threshold and recovered');
  return 0;
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) {
  const args = process.argv.slice(2);
  try {
    process.exitCode = args.includes('--drill') ? await drill() : (await runProbe()).exitCode;
  } catch (err) {
    console.error(`availability probe: ${err.message}. See docs/MONITORING.md.`);
    process.exitCode = 2;
  }
}
