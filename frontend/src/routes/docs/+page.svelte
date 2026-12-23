<script lang="ts">
  import '#lib/marketing/marketing.css';
  import { BookOpen, Bot, Code2, Terminal } from '@lucide/svelte';
  import MarketingHeader from '#lib/components/marketing/MarketingHeader.svelte';
  import MarketingFooter from '#lib/components/marketing/MarketingFooter.svelte';
</script>

<svelte:head>
  <title>Documentation · Slimlytics</title>
  <meta
    name="description"
    content="Slimlytics documentation hub: getting started, MCP agent setup, CLI automation, and API reference."
  />
</svelte:head>

<div class="mkt-shell">
  <MarketingHeader />
  <main id="main" class="mkt-page">
    <header class="mkt-page-head">
      <p class="eyebrow">Documentation</p>
      <h1>Get productive quickly</h1>
      <p class="mkt-lead">
        Create an account, add a site, install the tracker, and explore reports. Connect your agent with MCP for automatic setup, use the CLI for
        automation, or use the HTTP API for integrations.
      </p>
    </header>

    <section class="mkt-section">
      <div class="docs-grid">
        <article id="tracking-setup" class="feature-card docs-card">
          <BookOpen size={22} aria-hidden="true" />
          <h2>Getting started</h2>
          <ol class="docs-steps">
            <li><a href="/register">Create an account</a> and sign in.</li>
            <li>Add a site from the dashboard workspace.</li>
            <li>
              Open Settings for your site and find Anti-adblock tracking. Copy the script tag into
              your site’s HTML, or choose your web server to generate first-party proxy routes.
            </li>
            <li>
              In Settings, use Check installation under Collection to test the script, proxy routes,
              keys, allowed origin and Content-Security-Policy on your live page and confirm events arrive.
            </li>
            <li>Open Overview and Spy as traffic arrives.</li>
          </ol>
          <a class="primary" href="/register">Start free in the cloud</a>
        </article>
        <article id="nextjs" class="feature-card docs-card">
          <Code2 size={22} aria-hidden="true" />
          <h2>Next.js</h2>
          <p>
            Install <code>@slimlytics/tracker</code>, set <code>NEXT_PUBLIC_SLIMLYTICS_WRITE_KEY</code> to the site
            write key, and render <code>{'<SlimlyticsAnalytics />'}</code> once in <code>app/layout.tsx</code>. It
            uses <code>@slimlytics/tracker/nextjs</code>, which records each route once and supports custom
            events, consent and disabling. It reports misconfiguration through <code>diagnostics()</code>.
          </p>
          <p>Never put an API token in a <code>NEXT_PUBLIC_</code> variable; Next.js embeds it at build time.</p>
          <a href="https://github.com/djedi/slimlytics/blob/main/docs/NEXTJS.md">Build the package and copy the client component</a>
        </article>
        <article id="sveltekit" class="feature-card docs-card">
          <Code2 size={22} aria-hidden="true" />
          <h2>SvelteKit</h2>
          <p>
            Install <code>@slimlytics/tracker</code>, set <code>PUBLIC_SLIMLYTICS_WRITE_KEY</code> to the site write
            key, and call <code>recordNavigation</code> from <code>afterNavigate</code> in
            <code>src/routes/+layout.svelte</code>. <code>@slimlytics/tracker/sveltekit</code> records each route once,
            supports custom events, consent and disabling, and reports misconfiguration through
            <code>diagnostics()</code>.
          </p>
          <p>Never put an API token in a <code>PUBLIC_</code> variable; SvelteKit sends those to the browser.</p>
          <a href="https://github.com/djedi/slimlytics/blob/main/docs/SVELTEKIT.md">Read the SvelteKit guide</a>
        </article>
        <article id="astro" class="feature-card docs-card">
          <Code2 size={22} aria-hidden="true" />
          <h2>Astro</h2>
          <p>
            Install <code>@slimlytics/tracker</code> and add <code>slimlytics()</code> from
            <code>@slimlytics/tracker/astro</code> to <code>integrations</code> in <code>astro.config.mjs</code>, passing
            <code>PUBLIC_SLIMLYTICS_WRITE_KEY</code>. It records the first page and each view-transition navigation once,
            supports custom events, consent and disabling, and reports misconfiguration through
            <code>diagnostics()</code>.
          </p>
          <p>Never pass an API token to the integration; the build fails rather than bundle it for browsers.</p>
          <a href="https://github.com/djedi/slimlytics/blob/main/docs/ASTRO.md">Read the Astro guide</a>
        </article>
        <article id="nuxt" class="feature-card docs-card">
          <Code2 size={22} aria-hidden="true" />
          <h2>Nuxt</h2>
          <p>
            Install <code>@slimlytics/tracker</code> and call <code>installNuxtTracking()</code> from
            <code>@slimlytics/tracker/nuxt</code> in <code>plugins/slimlytics.client.ts</code>, passing
            <code>NUXT_PUBLIC_SLIMLYTICS_WRITE_KEY</code> through public runtime config. It records the first page and each
            router navigation once, supports custom events, consent and disabling, and reports misconfiguration through
            <code>diagnostics()</code>.
          </p>
          <p>Never put an API token in public runtime config; the plugin refuses it and never sends it.</p>
          <a href="https://github.com/djedi/slimlytics/blob/main/docs/NUXT.md">Read the Nuxt guide</a>
        </article>
        <article id="laravel" class="feature-card docs-card">
          <Code2 size={22} aria-hidden="true" />
          <h2>Laravel</h2>
          <p>
            Add a <code>slimlytics</code> entry to <code>config/services.php</code> reading
            <code>SLIMLYTICS_WRITE_KEY</code>, include the Blade partial in your layout, and call
            <code>startLaravelTracking()</code> from <code>@slimlytics/tracker/laravel</code> in
            <code>resources/js/app.js</code>. It records full page loads and Livewire, Inertia or Turbo navigations once,
            supports custom events, consent and disabling, and reports misconfiguration through <code>diagnostics()</code>.
          </p>
          <p>Never put an API token in that config entry; it is rendered into every page, and the tracker refuses tokens.</p>
          <a href="https://github.com/djedi/slimlytics/blob/main/docs/LARAVEL.md">Read the Laravel guide</a>
        </article>
        <article id="django" class="feature-card docs-card">
          <Code2 size={22} aria-hidden="true" />
          <h2>Django</h2>
          <p>
            Add <code>slimlytics_django</code> to <code>INSTALLED_APPS</code>, set <code>WRITE_KEY</code> in the
            <code>SLIMLYTICS</code> setting, and put <code>{'{% slimlytics %}'}</code> in your base template. No
            JavaScript bundler is needed. It records full page loads and htmx or Turbo navigations once, supports custom
            events, consent and disabling, and reports misconfiguration through <code>manage.py check</code>.
          </p>
          <p>Never put an API token in that setting; it is rendered into every page, and the app refuses tokens.</p>
          <a href="https://github.com/djedi/slimlytics/blob/main/docs/DJANGO.md">Read the Django guide</a>
        </article>
        <article id="wordpress" class="feature-card docs-card">
          <Code2 size={22} aria-hidden="true" />
          <h2>WordPress</h2>
          <p>
            Upload the Slimlytics plugin, activate it, and paste the site write key under
            <strong>Settings → Slimlytics</strong>. It records full page loads and in-page navigation once, supports custom
            events, the WP Consent API and disabling, and reports installation problems in <strong>Site Health</strong>.
          </p>
          <p>Never paste an API token there; the settings are rendered into every page, and the plugin refuses tokens.</p>
          <a href="https://github.com/djedi/slimlytics/blob/main/docs/WORDPRESS.md">Read the WordPress guide</a>
        </article>
        <article id="shopify" class="feature-card docs-card">
          <Code2 size={22} aria-hidden="true" />
          <h2>Shopify</h2>
          <p>
            Deploy the Slimlytics theme app extension to your store, turn it on under
            <strong>Theme editor → App embeds</strong>, and enter the site write key and collector endpoint. It records each
            storefront page once, supports custom events and disabling, and follows Shopify's Customer Privacy choices.
            Checkout is not measured.
          </p>
          <p>Never enter an API token there; the settings are rendered into every page, and the app embed refuses tokens.</p>
          <a href="https://github.com/djedi/slimlytics/blob/main/docs/SHOPIFY.md">Read the Shopify guide</a>
        </article>
        <article id="react-native" class="feature-card docs-card">
          <Code2 size={22} aria-hidden="true" />
          <h2>React Native</h2>
          <p>
            Install <code>@slimlytics/tracker</code>, call <code>getReactNativeAnalytics()</code> from
            <code>@slimlytics/tracker/react-native</code> with the site write key, collector endpoint and an allowed
            <code>appOrigin</code>, and report screens from <code>NavigationContainer</code> or Expo Router. It records each
            screen once on iOS and Android, supports custom events, consent and disabling, and tests the setup with
            <code>checkInstallation()</code>.
          </p>
          <p>Never put an API token in the app; anyone can unpack an app bundle, and the integration refuses tokens.</p>
          <a href="https://github.com/djedi/slimlytics/blob/main/docs/REACT_NATIVE.md">Read the React Native guide</a>
        </article>
        <article class="feature-card docs-card">
          <Bot size={22} aria-hidden="true" />
          <h2>MCP for agents</h2>
          <p>Connect Claude Code, Codex, or Hermes Agent with browser OAuth, then ask it to install analytics with first-party anti-adblock tracking.</p>
          <a class="secondary" href="/docs/mcp">Open MCP setup guide</a>
        </article>
        <article class="feature-card docs-card">
          <Terminal size={22} aria-hidden="true" />
          <h2>CLI</h2>
          <p>
            Automate account, site, and tracking setup with the installable <code>slimlytics</code> command.
          </p>
          <a class="secondary" href="/docs/cli">Open CLI documentation</a>
        </article>
        <article class="feature-card docs-card">
          <Code2 size={22} aria-hidden="true" />
          <h2>HTTP API</h2>
          <p>
            Interactive OpenAPI reference for authentication, sites, collection, reports, goals, and
            export.
          </p>
          <a class="secondary" href="/docs/api">Open API reference</a>
        </article>
      </div>
    </section>

    <section id="self-hosting" class="mkt-section mkt-section-alt">
      <div class="mkt-prose">
        <h2>Self-hosting</h2>
        <p>
          Generate a private <code>.env</code>, run <code>make up</code>, and open the app. Full
          deployment steps — including the production TLS overlay — live in the
          <a href="https://github.com/djedi/slimlytics#self-hosting-quick-start">self-hosting quick start</a>
          on GitHub.
        </p>
        <pre class="docs-snippet"><code>./scripts/generate-env.sh
make up
curl --fail http://localhost:8080/health</code></pre>
      </div>
    </section>
  </main>
  <MarketingFooter />
</div>
