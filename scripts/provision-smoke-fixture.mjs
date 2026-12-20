#!/usr/bin/env node
// Creates a disposable synthetic smoke fixture (one non-admin account owning one
// *.example.test site) on a LOOPBACK stack and prints the SMOKE_* variables for
// scripts/smoke-deployment.sh as KEY=value lines (for "$GITHUB_ENV" or `set -a; source`).
//
// Usage: node scripts/provision-smoke-fixture.mjs http://127.0.0.1:PORT
// It refuses any non-loopback URL: provision a deployment's fixture by hand (docs/E2E.md).
import { randomUUID } from 'node:crypto';

const base = process.argv[2] ?? '';
let url;
try {
  url = new URL(base);
} catch {
  url = null;
}
if (!url || url.protocol !== 'http:' || !['127.0.0.1', 'localhost'].includes(url.hostname) || !url.port) {
  console.error('Usage: provision-smoke-fixture.mjs http://127.0.0.1:PORT (disposable loopback stacks only)');
  process.exit(2);
}
const origin = url.origin;

async function call(path, init, expected) {
  const response = await fetch(`${origin}${path}`, {
    ...init,
    redirect: 'error',
    headers: { 'content-type': 'application/json', ...(init.headers ?? {}) }
  });
  if (response.status !== expected) {
    console.error(`${init.method ?? 'GET'} ${path.replace(/[0-9a-f-]{36}/g, '{id}')} returned ${response.status}`);
    process.exit(1);
  }
  return response.json();
}

const email = `smoke-${randomUUID()}@example.test`;
const password = randomUUID();
const registered = await call('/api/auth/register', {
  method: 'POST',
  body: JSON.stringify({ email, password, name: 'Deployment Smoke' })
}, 201);
const token = registered.accessToken ?? registered.token;
const site = await call('/api/sites', {
  method: 'POST',
  headers: { authorization: `Bearer ${token}` },
  body: JSON.stringify({
    name: 'Deployment smoke fixture',
    domain: `smoke-${randomUUID().slice(0, 8)}.example.test`,
    timezone: 'UTC',
    allowedOrigins: [origin],
    retentionDays: 30
  })
}, 201);

if (typeof site.id !== 'string' || !/^[a-f0-9-]{36}$/.test(site.id)) throw new Error('Invalid fixture id');
process.stdout.write(
  [`SMOKE_BASE_URL=${origin}`, `SMOKE_EMAIL=${email}`, `SMOKE_PASSWORD=${password}`, `SMOKE_SITE_ID=${site.id}`].join('\n') + '\n'
);
