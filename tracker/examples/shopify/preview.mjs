// Offline preview: `node preview.mjs`. Renders the example theme with the real app embed block and built script, and
// prints what a collector would receive. No Shopify account needed.
import { createServer } from 'node:http';
import { randomUUID } from 'node:crypto';
import { readFileSync, realpathSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { render } from './liquid.mjs';

const here = dirname(fileURLToPath(import.meta.url));
const extension = join(here, '..', '..', 'shopify', 'extensions', 'slimlytics');
const read = (...path) => readFileSync(join(...path), 'utf8');

const product = { title: 'Demo mug', handle: 'demo-mug', url: '/products/demo-mug', selected_or_first_available_variant: { id: 1 } };
const TEMPLATES = { '/': 'index', '/products/demo-mug': 'product', '/cart': 'cart', '/search': 'search' };

/** HTML for one storefront page, or undefined for an unknown path. */
export function renderPage(path, { settings = {}, designMode = false, consentRegion = false } = {}) {
  const template = TEMPLATES[path.split('?')[0]];
  if (!template) return undefined;
  const block = read(extension, 'blocks', 'slimlytics.liquid');
  const schema = JSON.parse(/{% schema %}([\s\S]*){% endschema %}/.exec(block)[1]);
  const defaults = Object.fromEntries(schema.settings.filter((s) => s.id).map((s) => [s.id, s.default]));
  const context = {
    request: { design_mode: designMode },
    routes: { root_url: '/', cart_url: '/cart', cart_add_url: '/cart/add', search_url: '/search' },
    collections: { all: { products: [product] } },
    product
  };
  const embed = render(block, { ...context, block: { settings: { ...defaults, ...settings } } },
    { asset_url: (name) => `/cdn/extensions/${name}` });
  const theme = { asset_url: (name) => `/cdn/assets/${name}` };
  return render(read(here, 'theme', 'layout', 'theme.liquid'), {
    ...context,
    // Shopify adds its own scripts and head app embeds here.
    content_for_header: `<meta name="preview-consent-region" content="${consentRegion}">
<script src="/preview/customer-privacy.js"></script>
${embed}`,
    content_for_layout: render(read(here, 'theme', 'templates', `${template}.liquid`), context, theme)
  }, theme);
}

export function createPreview({ settings = {}, designMode, consentRegion, script, log = console.log } = {}) {
  const key = randomUUID();
  const scripts = {
    '/preview/customer-privacy.js': () => read(here, 'customer-privacy.js'),
    '/cdn/assets/slimlytics-demo.js': () => read(here, 'theme', 'assets', 'slimlytics-demo.js'),
    '/cdn/extensions/slimlytics.js': () => script ?? read(extension, 'assets', 'slimlytics.js')
  };
  return createServer(async (request, response) => {
    const { pathname, search } = new URL(request.url, 'http://preview.invalid');
    const reply = (status, headers = {}, body = '') => response.writeHead(status, headers).end(body);
    try {
      if (request.method === 'POST' && pathname === '/cart/add') return reply(303, { location: '/cart' });
      if (request.method === 'POST' && pathname.startsWith('/api/collect/')) {
        let body = '';
        for await (const chunk of request) if ((body += chunk).length > 65_536) return reply(413, { connection: 'close' });
        let event;
        try { event = JSON.parse(body); } catch { return reply(400); }
        const properties = Object.keys(event?.properties ?? {}).length ? ` ${JSON.stringify(event.properties)}` : '';
        log(`${event?.name} ${event?.url}${properties}`.replace(/[\x00-\x1f\x7f]/g, ''));
        return reply(202);
      }
      if (request.method !== 'GET') return reply(405);
      if (Object.hasOwn(scripts, pathname)) return reply(200, { 'content-type': 'text/javascript; charset=utf-8' }, scripts[pathname]());
      const html = renderPage(pathname + search, {
        settings: { write_key: key, endpoint: `http://${request.headers.host}/api/collect`, ...settings }, designMode, consentRegion
      });
      return html ? reply(200, { 'content-type': 'text/html; charset=utf-8' }, html) : reply(404, {}, 'Not found');
    } catch (error) {
      log(`Preview error: ${error.message}`);
      return reply(500);
    }
  });
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try { read(extension, 'assets', 'slimlytics.js'); } catch {
    console.error('Build the script first: cd tracker && npm ci && npm run build');
    process.exit(1);
  }
  const { env } = process;
  const settings = {
    ...(env.SLIMLYTICS_WRITE_KEY ? { write_key: env.SLIMLYTICS_WRITE_KEY } : {}),
    ...(env.SLIMLYTICS_ENDPOINT ? { endpoint: env.SLIMLYTICS_ENDPOINT } : {}),
    require_consent: env.SLIMLYTICS_REQUIRE_CONSENT === 'true',
    disabled: env.SLIMLYTICS_DISABLED === 'true'
  };
  const port = Number(env.PORT ?? 9393);
  createPreview({ settings, designMode: env.DESIGN_MODE === 'true', consentRegion: env.CONSENT_REGION === 'true' })
    .listen(port, '127.0.0.1', () => console.log(`Open http://localhost:${port}/`));
}
