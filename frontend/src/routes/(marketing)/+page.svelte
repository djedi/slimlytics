<script lang="ts">
  import {
    Activity,
    ArrowRight,
    Bot,
    Check,
    CircleDot,
    Globe2,
    Goal,
    Play,
    Radio,
    Server,
    Shield,
    ShieldCheck,
    TrendingUp
  } from '@lucide/svelte';
  import PricingCards from '#lib/components/marketing/PricingCards.svelte';
  import { evidenceText, kindLabels } from '#lib/attention.ts';
  import { demoAttention } from '#lib/marketing/demo-portfolio.ts';
  import { howItWorks, positioningPillars, privacyHighlights, productFeatures } from '#lib/marketing/features.ts';

  const findings = demoAttention(7, 'priority').findings;
  const pillarIcons = [TrendingUp, ShieldCheck, Bot];
  const featureIcons = [ShieldCheck, Radio, TrendingUp, Goal, Globe2, Server];
</script>

<svelte:head>
  <title>Slimlytics · Stop checking your analytics. Start acting on them.</title>
  <meta
    name="description"
    content="Private, cookieless web analytics that ranks what needs attention across your sites, says what to do next and gives your coding agent the same findings. Try the demo."
  />
</svelte:head>

<main id="main">
  <div class="mkt-hero-band">
    <section class="mkt-hero">
      <div class="mkt-hero-copy">
        <h1>Stop checking your analytics. <em>Start acting on them.</em></h1>
        <p class="mkt-lead">
          Slimlytics watches all your sites without tracking cookies, ranks what changed and tells
          you what to do next. Your coding agent can read the same findings.
        </p>
        <div class="mkt-hero-actions">
          <a class="primary" href="/register" data-slimlytics-cta="home_hero_start">Start free in the cloud <ArrowRight class="mkt-arrow" size={17} aria-hidden="true" /></a>
          <a class="secondary" href="/demo" data-slimlytics-cta="home_hero_demo">Try the demo</a>
        </div>
        <p class="mkt-hero-note">
          No card required. Self-hosting is free: read the <a href="/docs#self-hosting">self-hosting guide</a>.
        </p>
        <a class="mkt-tour-link" href="#tour">See the 30-second tour <ArrowRight size={16} aria-hidden="true" /></a>
      </div>

      <aside class="mkt-hero-preview mkt-mascot-preview" aria-label="Sample findings">
        <div class="mkt-hero-mascot" aria-hidden="true">
          <img src="/images/mascot/meerkat-wave.webp" width="160" height="240" alt="" fetchpriority="high" />
        </div>
        <div class="mkt-preview-card">
          <div class="mkt-preview-top">
            <strong>Needs attention</strong>
            <span>Sample data · last 7 full days</span>
          </div>
          <ol class="mkt-preview-findings">
            {#each findings as finding (finding.kind)}
              <li class={finding.severity}>
                <small>{kindLabels[finding.kind]} · {finding.siteName}</small>
                <strong>{finding.title}</strong>
                <span>{evidenceText(finding)}</span>
              </li>
            {/each}
          </ol>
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

  <section class="mkt-section" aria-labelledby="decisions-title">
    <div class="mkt-section-head">
      <h2 id="decisions-title">From numbers to decisions</h2>
      <p>Open one list instead of a dashboard for every site.</p>
    </div>
    <div class="why-grid">
      {#each positioningPillars as pillar, index}
        {@const Icon = pillarIcons[index] ?? Activity}
        <article class="feature-card">
          <span class="feature-icon"><Icon size={22} aria-hidden="true" /></span>
          <h3>{pillar.title}</h3>
          <p>{pillar.body}</p>
          <a class="mkt-feature-link" href={pillar.href}
            >{pillar.linkLabel} <ArrowRight class="mkt-arrow" size={15} aria-hidden="true" /></a
          >
        </article>
      {/each}
    </div>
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
        <a class="primary" href="/docs/mcp" data-slimlytics-cta="home_agent_guide">Read the agent guide <ArrowRight class="mkt-arrow" size={17} aria-hidden="true" /></a>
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
      <h2>Find out what to fix first</h2>
      <p>
        Create an account, add your site and install one script tag. Live activity shows up first;
        findings follow once there is enough history to compare.
      </p>
      <div class="mkt-hero-actions">
        <a class="primary" href="/register" data-slimlytics-cta="home_footer_start">Start free in the cloud</a>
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
