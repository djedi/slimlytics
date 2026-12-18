<script lang="ts">
  import { PUBLIC_DEMO_MODE } from '$app/env/public';
  import {
    Activity,
    ArrowRight,
    Check,
    CircleDot,
    Eye,
    FileText,
    Globe2,
    Goal,
    Play,
    Radio,
    Server,
    Shield,
    ShieldCheck,
    TrendingUp,
    Users
  } from '@lucide/svelte';
  import PricingCards from '#lib/components/marketing/PricingCards.svelte';
  import { howItWorks, privacyHighlights, productFeatures } from '#lib/marketing/features.ts';
  import { sparklinePoints } from '#lib/ui.ts';

  const demo = PUBLIC_DEMO_MODE === 'true';
  const trend = [42, 48, 45, 61, 58, 72, 68, 80, 76, 88, 84, 95];
  const previous = [38, 40, 44, 47, 46, 52, 55, 57, 60, 62, 61, 66];
  const featureIcons = [ShieldCheck, Radio, TrendingUp, Goal, Globe2, Server];
  const topPages = [
    { path: '/', views: '2,184', width: 1 },
    { path: '/pricing', views: '1,206', width: 0.56 },
    { path: '/docs/mcp', views: '864', width: 0.4 },
    { path: '/blog/launch', views: '512', width: 0.24 }
  ];
</script>

<svelte:head>
  <title>Slimlytics · Private web analytics</title>
  <meta
    name="description"
    content="Privacy-first, cookieless web analytics with real-time Spy, multi-site reports, MCP agent setup, and self-hosting. Know what works — skip the noise."
  />
</svelte:head>

<main id="main">
  <div class="mkt-hero-band">
    <section class="mkt-hero">
      <div class="mkt-hero-copy">
        <h1>Private, real-time web analytics</h1>
        <p class="mkt-lead">
          See which pages people visit, where they came from, and which visits lead to goals like
          signups. Follow activity as it happens, without tracking cookies.
        </p>
        <div class="mkt-hero-actions">
          <a class="primary" href="/register">Start free in the cloud <ArrowRight class="mkt-arrow" size={17} aria-hidden="true" /></a>
          <a class="secondary" href="/docs#self-hosting">Self-hosting guide</a>
          {#if demo}
            <a class="secondary" href="/login">Explore demo</a>
          {/if}
        </div>
        <p class="mkt-hero-note">No card required. Self-hosting is free.</p>
        <a class="mkt-tour-link" href="#tour">See the 30-second tour <ArrowRight size={16} aria-hidden="true" /></a>
      </div>

      <aside class="mkt-hero-preview mkt-mascot-preview" aria-label="Sample dashboard">
        <div class="mkt-hero-mascot" aria-hidden="true">
          <img src="/images/mascot/meerkat-wave.webp" width="160" height="240" alt="" fetchpriority="high" />
        </div>
        <div class="mkt-preview-card">
          <div class="mkt-preview-top">
            <strong>Sample dashboard</strong>
            <span>Last 28 days</span>
          </div>
          <div class="mkt-preview-metrics">
            <div><small>Visitors</small><strong>3,421</strong><span>+12.8%</span></div>
            <div><small>Page views</small><strong>8,754</strong><span>+9.4%</span></div>
            <div><small>Bounce</small><strong>38%</strong><span>−3.1 pts</span></div>
          </div>
          <svg class="mkt-preview-chart" viewBox="0 0 300 70" preserveAspectRatio="none" role="img" aria-label="Sample traffic trend rising over 28 days">
            <defs>
              <linearGradient id="mkt-fade" x1="0" y1="0" x2="0" y2="1">
                <stop offset="0" stop-color="#34d399" stop-opacity=".35" />
                <stop offset="1" stop-color="#34d399" stop-opacity="0" />
              </linearGradient>
            </defs>
            <polygon points={`0,70 ${sparklinePoints(trend, 300, 64)} 300,70`} fill="url(#mkt-fade)" />
            <polyline class="line-2" points={sparklinePoints(previous, 300, 64)} />
            <polyline class="line" points={sparklinePoints(trend, 300, 64)} />
          </svg>
          <div class="mkt-preview-split">
            <div>
              <p class="mkt-preview-label">Top pages</p>
              <ul class="mkt-bars">
                {#each topPages as page}
                  <li style={`--w:${page.width}`}><span>{page.path}</span><b>{page.views}</b></li>
                {/each}
              </ul>
            </div>
            <div>
              <p class="mkt-preview-label">Example activity</p>
              <ul class="mkt-preview-feed">
                <li><Eye size={16} aria-hidden="true" /><span><strong>/pricing</strong><small>Berlin · pageview</small></span></li>
                <li><FileText size={16} aria-hidden="true" /><span><strong>/docs</strong><small>Austin · pageview</small></span></li>
                <li><Users size={16} aria-hidden="true" /><span><strong>signup</strong><small>Tokyo · goal</small></span></li>
              </ul>
            </div>
          </div>
          <p class="mkt-preview-privacy"><ShieldCheck size={16} aria-hidden="true" /> 0 tracking cookies</p>
        </div>
      </aside>
    </section>
  </div>

  <section class="mkt-proof" aria-label="At a glance">
    <ul>
      <li><strong>0</strong><span>tracking cookies</span></li>
      <li><a href="/docs#tracking-setup"><strong>1 tag</strong> <span>first-party script install</span></a></li>
      <li><a href="/docs/mcp"><strong>Coding agents</strong><span>can install and verify tracking</span></a></li>
      <li><strong>$0</strong><span>to run it yourself</span></li>
    </ul>
  </section>

  <section id="tour" class="mkt-section mkt-video-section" aria-labelledby="tour-title">
    <div class="mkt-section-head center">
      <h2 id="tour-title">Slimlytics in 30 seconds</h2>
      <p>Privacy-first analytics, a live visitor stream, and setup your AI agent can do for you.</p>
    </div>
    <div class="mkt-video-stage">
      <figure class="mkt-video">
        <video
          controls
          playsinline
          preload="none"
          width="1920"
          height="1080"
          poster="/video/slimlytics-promo-poster.jpg"
          aria-describedby="tour-transcript"
          data-tour-video
        >
          <source src="/video/slimlytics-promo.mp4" type="video/mp4" />
          <a href="/video/slimlytics-promo.mp4">Download the 30-second tour (MP4)</a>
        </video>
        <button class="mkt-video-play" type="button" data-tour-play hidden aria-label="Play the 30-second tour">
          <Play size={34} aria-hidden="true" />
        </button>
        <img class="mkt-video-mascot" src="/images/mascot/meerkat-watch.webp" width="144" height="142" alt="" loading="lazy" />
        <figcaption id="tour-transcript" class="sr-only">
          A 30-second tour set to music. Slimlytics: know what works, skip the noise. All the insight, none
          of the creepy: no cookies, no fingerprinting, no session replay, and Do Not Track and Global
          Privacy Control are respected. Real-time Spy: watch visitors arrive live, with every page
          view and goal streaming in as it happens. Every number that matters, nothing that doesn’t:
          visitors, page views, bounce rate, and visit length over time. Just ask your AI agent to
          install it: Claude Code, Codex, Hermes, or any MCP client adds tracking and verifies it.
          Open source, run it your way: self-host with Docker Compose, or let Slimlytics Cloud run it.
          Analytics you’ll actually love. Start free at slimlytics.com.
        </figcaption>
      </figure>
      <p class="mkt-tour-status" data-tour-status role="status">
        <span></span>
        <a href="/video/slimlytics-promo.mp4" download hidden>Download the tour</a>
      </p>
    </div>
  </section>

  <section id="features" class="mkt-section">
    <div class="mkt-section-head">
      <h2>See what brings people to your site</h2>
      <p>Explore traffic sources, live activity, and the actions visitors take.</p>
    </div>
    <div class="feature-grid">
      {#each productFeatures as feature, index}
        {@const Icon = featureIcons[index] ?? Activity}
        <article class="feature-card" class:mkt-feature-illustrated={index <= 2}>
          {#if index === 0 || index === 2}
            <img class="mkt-feature-mascot" src={`/images/mascot/meerkat-${index === 0 ? 'shield' : 'reports'}.webp`} width="132" height="132" alt="" loading="lazy" />
          {:else if index === 1}
            <img class="mkt-feature-mascot" src="/images/mascot/meerkat-lookout.webp" width="452" height="736" alt="" loading="lazy" decoding="async" />
          {/if}
          <span class="feature-icon"><Icon size={22} aria-hidden="true" /></span>
          <h3>{feature.title}</h3>
          <p>{feature.body}</p>
          {#if 'href' in feature}
            <a class="mkt-feature-link" href={feature.href}
              >{feature.linkLabel} <ArrowRight class="mkt-arrow" size={15} aria-hidden="true" /></a
            >
          {/if}
        </article>
      {/each}
    </div>
  </section>

  <section class="mkt-dark" aria-labelledby="agents-title">
    <div class="mkt-split">
      <div>
        <h2 id="agents-title">Ask your coding agent to install analytics</h2>
        <p>
          Slimlytics ships a remote MCP server with browser OAuth. Connect Claude Code, Codex, or
          Hermes once, then let your agent create the site, wire first-party routes, and verify
          collection.
        </p>
        <ul class="mkt-checks">
          <li><Check size={18} aria-hidden="true" />No API keys pasted into config — log in through your browser</li>
          <li><Check size={18} aria-hidden="true" />Returns Caddy, Nginx, or Apache proxy routes plus the script tag</li>
          <li><Check size={18} aria-hidden="true" />Query reports and marketing briefs straight from the terminal</li>
        </ul>
        <a class="primary" href="/docs/mcp">Read the agent guide <ArrowRight class="mkt-arrow" size={17} aria-hidden="true" /></a>
      </div>
      <div class="mkt-agent-demo">
        <img class="mkt-agent-mascot" src="/images/mascot/meerkat-helper.webp" width="576" height="736" alt="" loading="lazy" decoding="async" />
        <div class="mkt-terminal" role="img" aria-label="Terminal session connecting Claude Code to Slimlytics and installing analytics">
        <div class="mkt-terminal-bar" aria-hidden="true"><i></i><i></i><i></i><span>~/shop — claude</span></div>
        <pre aria-hidden="true"><span class="t-p">$</span> claude mcp add --transport http slimlytics https://slimlytics.com/api/mcp
<span class="t-m">Added HTTP MCP server slimlytics</span>

<span class="t-p">&gt;</span> Set up Slimlytics for https://shop.example.com behind Nginx and verify it.

<span class="t-a">● slimlytics · setup_site</span> <span class="t-m">(domain: shop.example.com, serverType: nginx)</span>
<span class="t-a">● Edit</span> <span class="t-m">deploy/nginx/shop.conf  +14 lines</span>
<span class="t-a">● Edit</span> <span class="t-m">src/app.html  +1 line</span>
<span class="t-a">● Bash</span> <span class="t-m">curl -fsS $scriptTestUrl  →  200</span>
<span class="t-ok">✓ First-party tracker live. First page view recorded.</span></pre>
        </div>
      </div>
    </div>
  </section>

  <section class="mkt-section mkt-section-alt">
    <div class="mkt-section-head center">
      <h2>Live in three steps</h2>
    </div>
    <ol class="how-grid">
      {#each howItWorks as step}
        <li>
          <span class="how-step" aria-hidden="true">{step.step}</span>
          <h3>{step.title}</h3>
          <p>
            {step.body}
            {#if 'href' in step}
              <a href={step.href}>{step.linkLabel}</a>
            {/if}
          </p>
        </li>
      {/each}
    </ol>
  </section>

  <section class="mkt-section">
    <div class="privacy-strip">
      <div>
        <h2>Analytics that respect your visitors</h2>
        <p>
          Slimlytics answers site-analytics questions without building cross-site identity profiles.
        </p>
        <a class="secondary" href="/privacy">Read the privacy model <ArrowRight class="mkt-arrow" size={17} aria-hidden="true" /></a>
      </div>
      <ul>
        {#each privacyHighlights as item}
          <li><Shield size={18} aria-hidden="true" />{item}</li>
        {/each}
      </ul>
    </div>
  </section>

  <section class="mkt-section mkt-section-alt" aria-labelledby="pricing-teaser-title">
    <div class="mkt-section-head center">
      <h2 id="pricing-teaser-title">Every feature on every plan</h2>
      <p>Self-host the open-source product for free, or start free in the cloud. Paid plans from $7 a month.</p>
    </div>
    <PricingCards compact />
    <p class="mkt-center">
      <a class="secondary" href="/pricing">Compare plans in detail</a>
    </p>
  </section>

  <section class="mkt-section mkt-cta">
    <div class="mkt-cta-inner">
      <img class="mkt-team-mascot" src="/images/mascot/meerkat-team.webp" width="736" height="496" alt="" loading="lazy" decoding="async" />
      <h2>Start measuring your site</h2>
      <p>Create an account, add your site, and see private, useful analytics in minutes.</p>
      <div class="mkt-hero-actions">
        <a class="primary" href="/register">Start free in the cloud</a>
        <a class="secondary" href="/docs">Read the docs</a>
      </div>
      <ul class="mkt-cta-stats" aria-label="Product highlights">
        <li><Activity size={16} aria-hidden="true" /> Live Spy stream</li>
        <li><Globe2 size={16} aria-hidden="true" /> Multi-site workspace</li>
        <li><CircleDot size={16} aria-hidden="true" /> Cookieless defaults</li>
      </ul>
    </div>
  </section>
</main>
