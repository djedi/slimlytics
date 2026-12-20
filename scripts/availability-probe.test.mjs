import test from 'node:test';
import assert from 'node:assert/strict';
import { createServer } from 'node:http';
import { mkdtemp, stat, readFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { randomBytes, randomUUID } from 'node:crypto';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { runChecks, evaluate, loadConfig, runProbe } from './availability-probe.mjs';

const script = fileURLToPath(new URL('./availability-probe.mjs', import.meta.url));

// Disposable fixture: a fake Slimlytics with per-component knobs. Credentials are random per run.
async function fixture(overrides = {}) {
  const token = `t${randomBytes(18).toString('hex')}`;
  const writeKey = randomUUID();
  const siteId = randomUUID();
  const state = {
    frontend: 200, health: 200, ready: 200, collect: 200, events: 200,
    newest: new Date().toISOString(), hang: null, seenAuth: [], ...overrides
  };
  const server = createServer((req, res) => {
    const url = new URL(req.url, 'http://x');
    const send = (status, body, type = 'application/json') => {
      res.writeHead(status, { 'content-type': type });
      res.end(typeof body === 'string' ? body : JSON.stringify(body));
    };
    if (state.hang && url.pathname.startsWith(state.hang)) return; // never answers
    if (url.pathname === '/app') return send(state.frontend, state.shell ?? '<body data-sveltekit-preload-data="hover">', 'text/html');
    if (url.pathname === '/health') return send(state.health, state.bad ?? { status: 'ok', revision: 'abc' });
    if (url.pathname === '/ready') return send(state.ready, { status: state.ready === 200 ? 'ready' : 'error' });
    if (url.pathname === `/api/collect/${writeKey}` && req.method === 'GET') return send(state.collect, state.bad ?? { status: 'ok' });
    if (url.pathname === `/api/sites/${siteId}/collection-health`) {
      state.seenAuth.push(req.headers.authorization);
      if (req.headers.authorization !== `Bearer ${token}`) return send(401, { error: 'unauthorized' });
      return send(state.events, { lastAcceptedAt: state.newest });
    }
    send(404, { error: 'not found' });
  });
  await new Promise((r) => server.listen(0, '127.0.0.1', r));
  const base = `http://127.0.0.1:${server.address().port}`;
  const env = {
    PROBE_BASE_URL: base, PROBE_WRITE_KEY: writeKey, PROBE_SITE_ID: siteId,
    PROBE_API_TOKEN: token, PROBE_TIMEOUT_MS: '300', PROBE_STALE_MINUTES: '60'
  };
  return { state, env, token, close: () => { server.closeAllConnections(); return new Promise((r) => server.close(r)); } };
}

const byName = (results) => Object.fromEntries(results.map((r) => [r.component, r]));

test('happy path: every component passes', async () => {
  const f = await fixture();
  try {
    const results = byName(await runChecks(loadConfig(f.env)));
    for (const c of ['frontend', 'api', 'ingestion', 'freshness']) assert.equal(results[c].ok, true, c);
    assert.ok(f.state.seenAuth.every((h) => h === `Bearer ${f.token}`));
  } finally { await f.close(); }
});

test('distinguishes frontend, API, ingestion and stale data failures', async () => {
  const cases = [
    [{ shell: '<html>maintenance</html>' }, 'frontend'],
    [{ events: 403 }, 'freshness'],
    [{ frontend: 502 }, 'frontend'],
    [{ ready: 503 }, 'api'],
    [{ collect: 404 }, 'ingestion'],
    [{ newest: new Date(Date.now() - 3 * 3600_000).toISOString() }, 'freshness'],
    [{ newest: null }, 'freshness']
  ];
  for (const [knobs, failing] of cases) {
    const f = await fixture(knobs);
    try {
      const results = byName(await runChecks(loadConfig(f.env)));
      for (const [name, r] of Object.entries(results)) assert.equal(r.ok, name !== failing, `${failing}: ${name}`);
    } finally { await f.close(); }
  }
});

test('stale data is reported separately from an API outage', async () => {
  const f = await fixture({ newest: new Date(Date.now() - 2 * 3600_000).toISOString() });
  try {
    const r = byName(await runChecks(loadConfig(f.env)));
    assert.equal(r.api.ok, true);
    assert.match(r.freshness.detail, /stale/);
  } finally { await f.close(); }
});

test('a hung endpoint fails within the timeout', async () => {
  const f = await fixture({ hang: '/ready' });
  try {
    const started = Date.now();
    const r = byName(await runChecks(loadConfig(f.env)));
    assert.equal(r.api.ok, false);
    assert.match(r.api.detail, /timed out/);
    assert.ok(Date.now() - started < 3000);
  } finally { await f.close(); }
});

test('the API token never appears in results', async () => {
  const f = await fixture({ events: 500 });
  try {
    const text = JSON.stringify(await runChecks(loadConfig(f.env)));
    assert.ok(!text.includes(f.token));
    assert.ok(!text.includes(f.env.PROBE_WRITE_KEY));
  } finally { await f.close(); }
});

test('optional checks are skipped, not failed, when unconfigured', async () => {
  const f = await fixture();
  try {
    const { PROBE_WRITE_KEY, PROBE_API_TOKEN, PROBE_SITE_ID, ...env } = f.env;
    const r = byName(await runChecks(loadConfig(env)));
    assert.equal(r.ingestion.skipped, true);
    assert.equal(r.freshness.skipped, true);
    assert.equal(r.ingestion.ok, true);
  } finally { await f.close(); }
});

test('config validation rejects plain HTTP off loopback and bad numbers', () => {
  assert.throws(() => loadConfig({}), /PROBE_BASE_URL/);
  assert.throws(() => loadConfig({ PROBE_BASE_URL: 'http://example.test' }), /HTTPS/);
  assert.throws(() => loadConfig({ PROBE_BASE_URL: 'https://example.test', PROBE_FAILURE_THRESHOLD: '0' }), /THRESHOLD/);
  assert.throws(() => loadConfig({ PROBE_BASE_URL: 'https://example.test', PROBE_API_TOKEN: 'x' }), /PROBE_SITE_ID/);
});

test('alerts only after consecutive failures and sends one recovery', () => {
  const fail = [{ component: 'api', ok: false, detail: '/ready returned 503' }];
  const pass = [{ component: 'api', ok: true, detail: 'ok' }];
  let state = {};
  const steps = [fail, fail, fail, fail, pass, pass].map((results) => {
    const out = evaluate(state, results, 3, '2026-01-01T00:00:00Z');
    state = out.state;
    return out.notifications.map((n) => `${n.kind}:${n.component}`);
  });
  assert.deepEqual(steps, [[], [], ['failure:api'], [], ['recovery:api'], []]);
});

test('a single blip below threshold never alerts nor recovers', () => {
  let { state } = evaluate({}, [{ component: 'frontend', ok: false, detail: 'x' }], 2);
  const out = evaluate(state, [{ component: 'frontend', ok: true, detail: 'ok' }], 2);
  assert.deepEqual(out.notifications, []);
});

test('runProbe persists state across independent runs and posts alerts to the webhook', async () => {
  const f = await fixture({ frontend: 503 });
  const posts = [];
  let reject = true;
  const hook = createServer((req, res) => {
    let body = '';
    req.on('data', (c) => (body += c)).on('end', () => { if (reject) res.statusCode = 503; else posts.push(JSON.parse(body)); res.end('ok'); });
  });
  await new Promise((r) => hook.listen(0, '127.0.0.1', r));
  const dir = await mkdtemp(join(tmpdir(), 'probe-'));
  const env = { ...f.env, PROBE_FAILURE_THRESHOLD: '2', PROBE_STATE_FILE: join(dir, 'state.json'),
    PROBE_ALERT_WEBHOOK: `http://127.0.0.1:${hook.address().port}/alert` };
  const log = () => {};
  try {
    assert.equal((await runProbe(env, log)).exitCode, 1);
    assert.equal(posts.length, 0);
    assert.equal((await runProbe(env, log)).exitCode, 2);
    assert.equal(posts.length, 0);
    reject = false;
    assert.equal((await runProbe(env, log)).exitCode, 1);
    assert.equal((await stat(env.PROBE_STATE_FILE)).mode & 0o777, 0o600);
    assert.equal(posts.length, 1);
    assert.match(posts[0].text, /FAILING frontend/);
    f.state.frontend = 200;
    assert.equal((await runProbe(env, log)).exitCode, 0);
    assert.equal(posts.length, 2);
    assert.match(posts[1].text, /RECOVERED frontend/);
    const saved = JSON.parse(await readFile(env.PROBE_STATE_FILE, 'utf8'));
    assert.equal(saved.components.frontend.failures, 0);
    assert.ok(!JSON.stringify(posts).includes(f.token));
  } finally {
    await f.close(); hook.close(); await rm(dir, { recursive: true });
  }
});

test('CLI failure drill proves alerting and recovery end to end without a deployment', () => {
  const run = spawnSync(process.execPath, [script, '--drill'], { encoding: 'utf8', timeout: 20000, env: { PATH: process.env.PATH } });
  assert.equal(run.status, 0, run.stdout + run.stderr);
  for (const c of ['frontend', 'api', 'ingestion', 'freshness']) {
    assert.match(run.stdout, new RegExp(`FAILING ${c}`));
    assert.match(run.stdout, new RegExp(`RECOVERED ${c}`));
  }
  assert.match(run.stdout, /drill passed/);
});

test('reject unsafe destinations and incomplete configuration', () => {
  const base = { PROBE_BASE_URL: 'https://example.test' };
  for (const extra of [{ PROBE_API_BASE_URL: 'http://example.test' },
    { PROBE_ALERT_WEBHOOK: 'http://example.test' }, { PROBE_SITE_ID: 'id' },
    { PROBE_ALERT_WEBHOOK: 'https://example.test' }, { PROBE_TIMEOUT_MS: '2147483648' }]) {
    assert.throws(() => loadConfig({ ...base, ...extra }));
  }
});

test('200 fallback pages do not prove API or ingestion health', async () => {
  const f = await fixture({ bad: '<html>maintenance</html>' });
  try {
    const r = byName(await runChecks(loadConfig(f.env)));
    assert.equal(r.api.ok, false);
    assert.equal(r.ingestion.ok, false);
  } finally { await f.close(); }
});

test('skipping a check cannot recover an outage', () => {
  const { state } = evaluate({}, [{ component: 'freshness', ok: false }], 1);
  const next = evaluate(state, [{ component: 'freshness', skipped: true, ok: true }], 1);
  assert.deepEqual(next.notifications, []);
  assert.equal(next.state.components.freshness.alerting, true);
});

test('CLI refuses to run without configuration', () => {
  const run = spawnSync(process.execPath, [script], { encoding: 'utf8', env: { PATH: process.env.PATH } });
  assert.equal(run.status, 2);
  assert.match(run.stderr, /PROBE_BASE_URL/);
});
