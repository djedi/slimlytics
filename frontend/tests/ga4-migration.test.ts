import { cleanup, fireEvent, render, screen } from '@testing-library/svelte';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { beforeEach, describe, expect, it } from 'vitest';
import Assistant from '../src/lib/components/marketing/Ga4MigrationAssistant.svelte';
import Page from '../src/routes/(marketing)/tools/ga4-migration/+page.svelte';
import MarketingFooter from '../src/lib/components/marketing/MarketingFooter.svelte';
import {
  MAX_EXPORT_BYTES,
  METRIC_DIFFERENCES,
  mapEvent,
  mapEvents,
  mapUtmParameter,
  parseCsv,
  validateExport
} from '../src/lib/ga4-migration';

const random = () => crypto.randomUUID().replace(/-/g, '');

describe('GA4 event mapping', () => {
  it('lets the final mapping column size to its explanatory content', () => {
    const component = readFileSync(resolve(__dirname, '../src/lib/components/marketing/Ga4MigrationAssistant.svelte'), 'utf8');
    expect(component).toMatch(/table td:last-child\s*\{\s*width:\s*auto;\s*\}/);
  });

  it('maps automatic, opt-in and custom events', () => {
    expect(mapEvent('page_view')).toMatchObject({ status: 'automatic', slimlytics: 'pageview' });
    expect(mapEvent('file_download')).toMatchObject({ status: 'opt-in', slimlytics: 'download', autoEvent: 'downloads' });
    expect(mapEvent('scroll')).toMatchObject({ status: 'opt-in', slimlytics: 'scroll_depth', autoEvent: 'scroll' });
    expect(mapEvent('purchase')).toMatchObject({ status: 'custom', slimlytics: 'purchase' });
    expect(mapEvent('purchase').code).toContain("Slimlytics.event('purchase'");
    expect(mapEvent('purchase').code).toMatch(/revenue.*currency/);
    const custom = mapEvent('newsletter_signup');
    expect(custom).toMatchObject({ status: 'custom', slimlytics: 'newsletter_signup' });
    expect(custom.goal).toEqual({ name: 'newsletter_signup', eventName: 'newsletter_signup' });
  });

  it('explains derived and unsupported events instead of dropping them', () => {
    expect(mapEvent('session_start').status).toBe('derived');
    expect(mapEvent('user_engagement').status).toBe('derived');
    expect(mapEvent('form_start').status).toBe('unsupported');
    expect(mapEvent('form_start').note).toBeTruthy();
  });

  it('dedupes pasted lists and rejects names the collector cannot accept', () => {
    const result = mapEvents('page_view, sign_up\nsign_up\n\n  \n' + 'x'.repeat(121) + '\nbad\u0007name');
    expect(result.mappings.map(m => m.ga4)).toEqual(['page_view', 'sign_up']);
    expect(result.invalid).toHaveLength(2);
  });

  it('maps UTM parameters and flags GA4-only ones', () => {
    expect(mapUtmParameter('utm_source')).toMatchObject({ supported: true, report: 'Campaigns' });
    expect(mapUtmParameter('UTM_TERM').supported).toBe(true);
    for (const key of ['utm_id', 'utm_source_platform', 'gclid']) expect(mapUtmParameter(key).supported, key).toBe(false);
  });

  it('documents expected metric differences', () => {
    const metrics = METRIC_DIFFERENCES.map(m => m.metric);
    expect(metrics).toEqual(expect.arrayContaining(['Users', 'Sessions', 'Engagement rate', 'Conversions']));
  });
});

describe('GA4 export validation', () => {
  it('maps combined page dimensions and checks URLs even in unsupported columns', () => {
    const secret = random();
    const report = validateExport(`Page path + query string and screen class,Full page URL,Link URL,Views\n/checkout?%65mail=${secret},example.test/?token=${secret},/go?code=${secret},1`);
    expect(report.redactedValues).toBe(3);
    expect(report.columns.map(c => c.target)).toEqual(['Pages', 'Pages', undefined, 'Pageviews']);
    expect(report.columns[2].status).toBe('unsupported');
    expect(JSON.stringify(report)).not.toContain(secret);
  });

  it('checks decoded query keys once per URL without inspecting values or fragments', () => {
    const secret = random();
    const report = validateExport(`Page location\nhttps://example.test/?%65mail=${secret}&%54oken=x\n/path?ref=y&access%5Ftoken=${secret}\n/?ref=%26email%3Dx\n/path#?email=x`);
    expect(report.redactedValues).toBe(2);
    expect(JSON.stringify(report)).not.toContain(secret);
  });

  it('checks landing-page query strings without returning private values', () => {
    const email = `${random()}@example.test`;
    const report = validateExport(`Landing page + query string,Event count\n/checkout?email=${email},1\n/home?utm_source=test,2`);
    expect(report.redactedValues).toBe(1);
    expect(report.columns[0]).toMatchObject({ status: 'mapped', target: 'Pages (entry)', nonEmpty: 2 });
    expect(JSON.stringify(report)).not.toContain(email);
  });

  it('rejects ambiguous counts, malformed quoting and missing events', () => {
    const result = validateExport('Event name,Event count\na,bad\nb,-1\nc,\n"d"junk,1\n,7\ne,"1,234"');
    expect(result.rejected.map(r => r.line)).toEqual([2, 3, 4, 5, 6]);
    expect(result.events[0].count).toBe(1234);
    expect(validateExport('Event name,event_name\na,b').errors.length).toBeTruthy();
    expect(validateExport('Event name\n' + 'a\n'.repeat(50001)).errors.length).toBeTruthy();
  });

  it('handles inherited keys and excludes markup from generated code', () => {
    expect(mapEvent('constructor').status).toBe('custom');
    expect(mapEvents('</script><script>alert(1)').invalid).toHaveLength(1);
    expect(validateExport('Event name\na@example.test').events).toEqual([]);
  });
  it('parses quoted CSV and GA4 comment headers', () => {
    expect(parseCsv('# comment\n"a,b",c\n"x ""y""",z\n')).toEqual({ rows: [['a,b', 'c'], ['x "y"', 'z']], comments: 1, firstLine: 2 });
  });

  it('maps known columns and lists unsupported fields with counts', () => {
    const csv = [
      '# Start date: 20260101',
      'Event name,Page path,Session source,Session medium,Session campaign,Country,Device category,Event count,Engagement time,Custom dimension',
      'page_view,/pricing,newsletter,email,spring,Germany,desktop,12,30,a',
      'sign_up,/register,(direct),(none),(not set),France,mobile,3,5,'
    ].join('\n');
    const report = validateExport(csv);
    expect(report.errors).toEqual([]);
    expect(report.rowCount).toBe(2);
    const status = Object.fromEntries(report.columns.map(c => [c.name, c.status]));
    expect(status['Event name']).toBe('mapped');
    expect(status['Page path']).toBe('mapped');
    expect(status['Session source']).toBe('mapped');
    expect(status['Engagement time']).toBe('unsupported');
    expect(status['Custom dimension']).toBe('unsupported');
    const unsupported = report.columns.find(c => c.name === 'Custom dimension')!;
    expect(unsupported.nonEmpty).toBe(1);
    expect(report.events).toEqual([
      expect.objectContaining({ name: 'page_view', rows: 1, count: 12 }),
      expect.objectContaining({ name: 'sign_up', rows: 1, count: 3 })
    ]);
    expect(report.events[1].mapping.status).toBe('custom');
  });

  it('reports malformed rows by line instead of silently skipping them', () => {
    const report = validateExport('Event name,Page path\npage_view,/a\nbroken\npage_view,/b,extra\n"unterminated,/c');
    expect(report.rowCount).toBe(1);
    expect(report.rejected.map(r => r.line)).toEqual([3, 4, 5]);
    expect(report.rejected.every(r => r.message)).toBe(true);
    expect(report.rowCount + report.rejected.length).toBe(4);
  });

  it('flags identifiers and redacts sensitive page parameters without echoing values', () => {
    const secret = random();
    const email = `${random()}@example.test`;
    const csv = `Event name,Page location,User ID,user_pseudo_id\npage_view,https://example.com/a?token=${secret}&ref=x,${email},${random()}`;
    const report = validateExport(csv);
    const status = Object.fromEntries(report.columns.map(c => [c.name, c.status]));
    expect(status['User ID']).toBe('identifier');
    expect(status['user_pseudo_id']).toBe('identifier');
    expect(report.redactedValues).toBe(1);
    const serialized = JSON.stringify(report);
    expect(serialized).not.toContain(secret);
    expect(serialized).not.toContain(email);
  });

  it('rejects empty, oversized and binary input', () => {
    expect(validateExport('').errors[0]).toMatch(/empty/i);
    expect(validateExport('Event name\n').errors[0]).toMatch(/no data rows/i);
    expect(validateExport('a'.repeat(MAX_EXPORT_BYTES + 1)).errors[0]).toMatch(/too large/i);
    expect(validateExport('PK\u0003\u0004binary').errors[0]).toMatch(/csv/i);
    expect(validateExport('foo,bar\n1,2').errors[0]).toMatch(/GA4 columns/i);
  });
});

describe('GA4 migration assistant UI', () => {
  beforeEach(() => cleanup());

  it('maps pasted events and generates install code with the write key placeholder', async () => {
    render(Assistant);
    await fireEvent.input(screen.getByLabelText(/GA4 event names/i), { target: { value: 'page_view\nsign_up\nform_start' } });
    expect(screen.getByRole('table', { name: /event mapping/i })).toHaveTextContent('sign_up');
    expect(screen.getByRole('table', { name: /event mapping/i })).toHaveTextContent(/not supported/i);
    expect(screen.getByLabelText(/install snippet/i).textContent).toContain('data-write-key="YOUR_WRITE_KEY"');
    expect(screen.getByLabelText(/goal suggestions/i)).toHaveTextContent('sign_up');
    expect(screen.getByLabelText(/install snippet/i).textContent).not.toContain('Slimlytics.event');
  });

  it('validates a pasted export locally and lists unsupported columns', async () => {
    render(Assistant);
    await fireEvent.input(screen.getByLabelText(/paste a GA4 CSV export/i), {
      target: { value: 'Event name,Engagement time\npage_view,3\nbroken,1,2' }
    });
    const results = screen.getByRole('region', { name: /export check/i });
    expect(results).toHaveTextContent(/Engagement time/);
    expect(results).toHaveTextContent(/unsupported/i);
    expect(results).toHaveTextContent(/line 3/i);
  });

  it('shows validation errors for bad input', async () => {
    render(Assistant);
    await fireEvent.input(screen.getByLabelText(/paste a GA4 CSV export/i), { target: { value: 'foo,bar\n1,2' } });
    expect(screen.getByRole('alert')).toHaveTextContent(/GA4 columns/i);
  });

  it('tracks dual-run checklist progress', async () => {
    render(Assistant);
    const boxes = screen.getAllByRole('checkbox');
    expect(boxes.length).toBeGreaterThan(3);
    await fireEvent.click(boxes[0]);
    expect(screen.getByText(new RegExp(`1 of ${boxes.length} checks done`))).toBeInTheDocument();
  });

  it('renders the page with privacy note and footer link', () => {
    render(Page);
    expect(screen.getByRole('heading', { level: 1 })).toHaveTextContent(/GA4/);
    expect(screen.getAllByText(/never uploaded/i).length).toBeGreaterThan(0);
    cleanup();
    render(MarketingFooter);
    expect(screen.getByRole('link', { name: /GA4 migration/i })).toHaveAttribute('href', '/tools/ga4-migration');
  });
});
