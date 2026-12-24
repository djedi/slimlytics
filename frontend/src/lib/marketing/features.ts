/** The homepage's three promises. `evidence` lists the docs that describe the shipped behavior. */
export const positioningPillars = [
  {
    title: 'Decide across every site',
    body: 'Needs attention checks your sites for tracking outages, traffic swings, declining organic pages and conversion drops. Each finding has its evidence and a next step.',
    href: '/demo',
    linkLabel: 'See how findings are ranked',
    evidence: ['docs/ATTENTION.md', 'docs/PORTFOLIO.md']
  },
  {
    title: 'Keep visitors private',
    body: 'Findings come from aggregate counts, not people. There are no tracking cookies, captured form values or cross-site profiles, and Do Not Track is respected.',
    href: '/privacy',
    linkLabel: 'See what is collected',
    evidence: ['docs/PRIVACY.md', 'docs/ATTENTION.md']
  },
  {
    title: 'Hand the work to your agent',
    body: 'Claude Code, Codex and Hermes connect through your browser and read the same findings with read-only tools. Ask for a fix or an issue draft, then review it.',
    href: '/docs/mcp#recipes-title',
    linkLabel: 'Browse agent recipes',
    evidence: ['docs/MCP.md', 'docs/PORTFOLIO_INTELLIGENCE.md']
  }
] as const;

export const productFeatures = [
  {
    title: 'Cookieless by default',
    body: 'Measure traffic without tracking cookies, invasive fingerprints, or form capture.'
  },
  {
    title: 'Real-time Spy',
    body: 'Watch live visitor activity over Server-Sent Events as people move through your site.'
  },
  {
    title: 'Traffic sources and reports',
    body: 'Pages, referrers, countries, devices, and campaigns — ranked and ready to export.'
  },
  {
    title: 'Goals & custom events',
    body: 'Track the actions that matter: signups, downloads, outbound clicks, and more.'
  },
  {
    title: 'First-party proxy',
    body: 'Serve the tracker from your domain with Clicky-style paths so ad blockers interfere less.'
  },
  {
    title: 'Self-host in minutes',
    body: 'Ship with Docker Compose, Caddy, PostgreSQL, and a small Rust API built for speed.',
    href: '/docs#self-hosting',
    linkLabel: 'Self-hosting guide'
  }
] as const;

export const howItWorks = [
  {
    step: '1',
    title: 'Create your account',
    body: 'Register in under a minute. No card required to start measuring.'
  },
  {
    step: '2',
    title: 'Install the tracker',
    body: 'Copy a tiny first-party script or generate proxy config for Caddy, Nginx, or Apache.',
    href: '/docs#tracking-setup',
    linkLabel: 'Read the tracking setup guide'
  },
  {
    step: '3',
    title: 'Read live, private insights',
    body: 'Open the dashboard for overview metrics, Spy, reports, and goals.'
  }
] as const;

export const privacyHighlights = [
  'No cross-site tracking or advertising profiles',
  'No session replay or form-field capture',
  'Sensitive query parameters redacted before storage',
  'Do Not Track and Global Privacy Control respected',
  'Site-scoped visitor IDs with rotating secrets'
] as const;
