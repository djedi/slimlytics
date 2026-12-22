<script lang="ts">
  import MarketingHeader from '#lib/components/marketing/MarketingHeader.svelte';
  import MarketingFooter from '#lib/components/marketing/MarketingFooter.svelte';
  import CodeBlock from '#lib/components/marketing/CodeBlock.svelte';
  import { agentRecipes, hosted as setup, configDownloadHref } from '../mcpRecipes';

  const mcpUrl = setup.url;

  const claudeConnect = setup.claude.command;
  const claudeUserScope = `claude mcp add --transport http --scope user slimlytics ${mcpUrl}`;
  const claudeProjectJson = setup.claude.projectJson;
  const claudeSettings = setup.claude.settingsJson;
  const claudeHeadless = `claude -p "Summarize last week's traffic for shop.example.com \\
  with the Slimlytics MCP server. Compare it with the week before." \\
  --allowedTools "mcp__slimlytics__list_sites,mcp__slimlytics__analytics_summary,mcp__slimlytics__dimension_report,mcp__slimlytics__marketing_brief" \\
  --disallowedTools "mcp__slimlytics__setup_site"`;
  const claudeToken = `claude mcp add --transport http slimlytics ${mcpUrl} \\
  --header "Authorization: Bearer $SLIMLYTICS_TOKEN"`;

  const downloads = [
    { name: '.mcp.json', href: configDownloadHref(setup.claude.projectJson, 'application/json'), client: 'Claude Code project server' },
    { name: 'settings.json', href: configDownloadHref(setup.claude.settingsJson, 'application/json'), client: 'Claude Code read-only permissions for .claude/settings.json' },
    { name: 'codex-config.toml', href: configDownloadHref(setup.codex.toml, 'application/toml'), client: 'Codex entry for ~/.codex/config.toml' },
    { name: 'hermes-config.yaml', href: configDownloadHref(setup.hermes.readOnlyYaml, 'application/yaml'), client: 'Hermes read-only entry for ~/.hermes/config.yaml' }
  ];
  const skillInstall = `# From a Slimlytics source checkout, run only the line for your client
mkdir -p ~/.claude/skills/slimlytics && cp -i skills/slimlytics/SKILL.md ~/.claude/skills/slimlytics/   # Claude Code
mkdir -p ~/.agents/skills/slimlytics && cp -i skills/slimlytics/SKILL.md ~/.agents/skills/slimlytics/   # Codex
mkdir -p ~/.hermes/skills/slimlytics && cp -i skills/slimlytics/SKILL.md ~/.hermes/skills/slimlytics/   # Hermes Agent`;

  const connectCommand = setup.codex.command;

  const hermesConfig = setup.hermes.yaml;
  const hermesCommands = `hermes mcp login slimlytics
hermes mcp test slimlytics`;
  const hermesReadOnly = setup.hermes.readOnlyYaml;

  const prompt =
    'Set up Slimlytics analytics for this website at https://shop.example.com. Use first-party anti-adblock delivery. This app runs behind Nginx. Install the routes and tracker, preserve the site’s consent policy, and verify collection.';

  const promptLibrary = [
    {
      title: 'Install on a framework or edge host',
      body: 'Add Slimlytics to this SvelteKit app deployed on Vercel. Call setup_site for https://blog.example.com, implement the two returned proxy paths as server routes that forward to the fixed Slimlytics origin, add the script tag to the root layout, and verify both test URLs after deploying a preview.'
    },
    {
      title: 'Weekly traffic summary',
      body: 'Using Slimlytics, summarize traffic for shop.example.com from last Monday through Sunday. Compare it with the previous week and call out the three pages and three referrers with the biggest change.'
    },
    {
      title: 'Campaign check',
      body: 'Pull the campaigns report for shop.example.com for the last 14 days. Which utm_campaign values brought visitors who reached the signup goal, and which ones only produced bounces?'
    },
    {
      title: 'Daily marketing brief',
      body: 'Get yesterday’s marketing_brief for shop.example.com. Turn it into three concrete actions for the content team, citing the supporting numbers.'
    },
    {
      title: 'Search Console gaps',
      body: 'Compare search_console_report queries with the pages report for the last 28 days. List queries with many impressions but a low click-through rate, and suggest title or description changes for the matching pages.'
    },
    {
      title: 'Fleet audit',
      body: 'List every Slimlytics site I can access. For each one, fetch tracking_setup and check the scriptTestUrl and beaconTestUrl. Report any site whose first-party routes are missing or failing.'
    }
  ];
</script>

<svelte:head>
  <title>MCP agent setup · Slimlytics</title>
  <meta
    name="description"
    content="Connect Claude Code, Codex, Hermes Agent, or any MCP client to Slimlytics with browser OAuth, then install privacy-minded analytics with first-party anti-adblock delivery."
  />
</svelte:head>

<div class="mkt-shell">
  <MarketingHeader />
  <main id="main" class="mkt-page">
    <header class="mkt-page-head">
      <p class="eyebrow">MCP agent setup</p>
      <h1>Set up analytics with your agent</h1>
      <p class="mkt-lead">
        Connect once, log in through your browser, and ask your coding agent to add analytics to each
        website. Slimlytics returns the site’s tracker and first-party proxy configuration for your
        agent to install.
      </p>
      <nav class="docs-nav" aria-label="Documentation navigation">
        <a href="/docs">Documentation overview</a>
        <a href="/docs/cli">CLI guide</a>
        <a href="/docs/api">API reference</a>
      </nav>
    </header>

    <section class="mkt-section docs-body" aria-labelledby="connect-title">
      <div class="mkt-prose">
        <h2 id="connect-title">1. Connect your agent</h2>
        <p>
          <a href="/register">Create a Slimlytics account</a>, then pick your agent. Every client uses
          the same Streamable HTTP endpoint with browser OAuth:
        </p>
        <CodeBlock code={mcpUrl} label="MCP server URL" lang="url" />
        <nav class="client-tabs" aria-label="Agent clients">
          <a href="#claude-code">Claude Code</a>
          <a href="#codex">Codex</a>
          <a href="#hermes">Hermes Agent</a>
          <a href="#other-clients">Other clients</a>
        </nav>

        <article id="claude-code" class="client">
          <h3>Claude Code</h3>
          <p>Add the server from your project directory:</p>
          <CodeBlock code={claudeConnect} label="Claude Code add command" />
          <p>
            Start <code>claude</code>, run <code>/mcp</code>, select <strong>slimlytics</strong>, and
            choose <strong>Authenticate</strong>. Your browser opens the Slimlytics consent screen; after
            you approve, the tools load in the current session. Check the connection any time with
            <code>claude mcp list</code> or <code>claude mcp get slimlytics</code>.
          </p>
          <p>
            By default the server is available only in the current project. Use
            <code>--scope user</code> to make it available everywhere you run Claude Code:
          </p>
          <CodeBlock code={claudeUserScope} label="Claude Code user-scope command" />
          <p>
            To share the connection with your team, commit a <code>.mcp.json</code> at the repository
            root (or run the add command with <code>--scope project</code>). It contains only the URL —
            each teammate authenticates with their own Slimlytics login.
          </p>
          <CodeBlock code={claudeProjectJson} label=".mcp.json" lang="json" />
          <p>
            Pre-approve the read-only reporting tools in <code>.claude/settings.json</code> so routine
            questions do not prompt for permission. This configuration denies site setup and goal changes.
          </p>
          <CodeBlock code={claudeSettings} label="Claude Code permissions" lang="json" />
          <p>
            Run reports non-interactively in scripts or CI-style jobs with print mode. Authenticate
            interactively once first; the stored OAuth token is reused. <code>--allowedTools</code> only
            pre-approves the reporting tools; <code>--disallowedTools</code> blocks <code>setup_site</code>
            even if your settings already allow it.
          </p>
          <CodeBlock code={claudeHeadless} label="Claude Code headless report" />
          <p>
            For unattended jobs that must never change sites, also connect with a personal API token
            limited to <code>sites:read analytics:read</code> (see <a href="#other-clients">other
            clients</a>). Slimlytics then rejects site setup regardless of client permissions.
          </p>
        </article>

        <article id="codex" class="client">
          <h3>Codex</h3>
          <p>Run these commands with the Codex CLI:</p>
          <CodeBlock code={connectCommand} label="connection commands" />
          <p>
            The browser shows the agent name and requested permissions. Enter your Slimlytics login and
            select <strong>Log in and authorize</strong>. Restart your agent session to load the tools.
            Your password stays in the browser login flow.
          </p>
          <p>
            To limit Codex to the reporting tools, use this entry in <code>~/.codex/config.toml</code>:
          </p>
          <CodeBlock code={setup.codex.toml} label="Codex read-only config" lang="toml" />
          <p>
            In the Codex IDE, add a Streamable HTTP server in MCP settings and select Authenticate. See
            the <a href="https://learn.chatgpt.com/docs/extend/mcp?surface=cli">official MCP guide</a>
            for more connection details.
          </p>
        </article>

        <article id="hermes" class="client">
          <h3>Hermes Agent</h3>
          <p>Add Slimlytics to <code>~/.hermes/config.yaml</code>:</p>
          <CodeBlock code={hermesConfig} label="Hermes config" lang="yaml" />
          <p>
            Then authorize and test the connection. Hermes prints an authorize URL, opens your browser,
            and waits for the OAuth callback on a local loopback port. Inside a running session, use
            <code>/reload-mcp</code> to pick up config changes.
          </p>
          <CodeBlock code={hermesCommands} label="Hermes commands" />
          <p>
            For an analyst-style assistant that should never create or change sites, expose only the
            reporting tools. Pair this with read-only scopes (see
            <a href="#permissions">permissions</a>).
          </p>
          <CodeBlock code={hermesReadOnly} label="Hermes read-only config" lang="yaml" />
        </article>

        <article id="other-clients" class="client">
          <h3>Other clients</h3>
          <p>
            Any agent that supports remote MCP OAuth with dynamic client registration can use the same
            endpoint. Clients that support only static bearer tokens can send a scoped personal API
            token instead — for example, in Claude Code:
          </p>
          <CodeBlock code={claudeToken} label="bearer token command" />
          <p>
            For your own Slimlytics deployment, replace <code>https://slimlytics.com</code> with its
            public HTTPS origin.
          </p>
        </article>
      </div>
    </section>

    <section class="mkt-section mkt-section-alt" aria-labelledby="ask-title">
      <div class="mkt-prose">
        <h2 id="ask-title">2. Ask for analytics installation</h2>
        <p>Open your website project in the agent and provide its production domain and hosting setup:</p>
        <blockquote>{prompt}</blockquote>
        <p>
          The <code>setup_site</code> tool creates or reuses the site by domain. It returns a script tag,
          exact proxy routes, and verification URLs. The default proxy type is Caddy; your agent can
          choose Nginx or Apache. Repeating setup reuses the same site.
        </p>
        <p>
          Your agent applies the returned configuration to the website using its normal repository and
          deployment tools. It needs access to your hosting configuration to finish deployment.
          Slimlytics does not independently deploy an unrelated website.
        </p>
        <p>
          For framework or edge hosting, have your agent implement the equivalent two exact server
          routes. Forward to the fixed Slimlytics origin, preserve the method, body, content type,
          Origin, Referer, and User-Agent, strip Cookie and Authorization, and remove upstream
          Set-Cookie. On the collection route, send the visitor’s IP as
          <code>X-Slimlytics-Client-IP</code> and the site’s proxy key as
          <code>X-Slimlytics-Proxy-Key</code>, or locations and visitor counts will reflect your web
          server instead of your visitors. The returned configuration reads the key from the
          <code>SLIMLYTICS_PROXY_KEY</code> environment variable; copy the key from the site’s
          Anti-adblock tracking settings into your server’s private environment.
          <code>tracking_setup</code> never returns the key itself, and <code>setup_site</code>
          returns it only once, for a site it has just created. Keep the proxy key out of
          repositories; it is a server-side secret. Avoid caching collection responses or accepting arbitrary
          upstream URLs.
        </p>
        <h3 id="prompts">Prompt library</h3>
        <p>These work the same in Claude Code, Codex, and Hermes once the server is connected.</p>
      </div>
      <div class="prompt-grid">
        {#each promptLibrary as item}
          <article>
            <h4>{item.title}</h4>
            <p>{item.body}</p>
          </article>
        {/each}
      </div>
    </section>

    <section class="mkt-section" aria-labelledby="skill-title">
      <div class="mkt-prose">
        <h2 id="skill-title">Install the Slimlytics skill</h2>
        <p>
          The <code>slimlytics</code> skill teaches your agent the workflows below and their safety
          rules. It uses the standard <code>SKILL.md</code> format, so the same folder works in Claude
          Code, Codex, and Hermes. It contains no credentials; the MCP connection handles login.
        </p>
        <CodeBlock code={skillInstall} label="skill install commands" />
        <p>
          Prefer files? These downloads are generated in your browser, contain only the server URL and
          tool lists, and never include a token. Merge entries into existing files rather than replacing them. Use the login steps above.
        </p>
        <ul class="downloads">
          {#each downloads as file}
            <li><a href={file.href} download={file.name}>Download {file.name}</a> — {file.client}</li>
          {/each}
        </ul>

        <h2 id="recipes-title">Agent workflow recipes</h2>
        <p>
          Each recipe uses only read-only tools. The skill never creates issues, tickets, or pull
          requests by default: issue drafts are shown to you as Markdown, and nothing is filed unless
          you ask after reviewing them.
        </p>
      </div>
      <div class="prompt-grid">
        {#each agentRecipes as recipe}
          <article id={recipe.id}>
            <h3>{recipe.title}</h3>
            <p>{recipe.summary}</p>
            <CodeBlock code={recipe.prompt} label={`${recipe.title} prompt`} lang="prompt" />
            <p class="tools">Tools: {recipe.tools.join(', ')}</p>
          </article>
        {/each}
      </div>
    </section>

    <section class="mkt-section mkt-section-alt" aria-labelledby="verify-title">
      <div class="mkt-prose">
        <h2 id="verify-title">3. Verify first-party delivery</h2>
        <ol class="docs-steps">
          <li>Install both proxy routes before adding the returned script tag. Validate the server configuration and reload it.</li>
          <li>Open <code>scriptTestUrl</code>; expect JavaScript with HTTP 200.</li>
          <li>Open <code>beaconTestUrl</code>; expect HTTP 200 with <code>{'{"status":"ok"}'}</code>. This check does not insert an event.</li>
          <li>Load a website page and confirm the tracker and collection requests use your website’s own origin.</li>
          <li>Confirm a page view in the dashboard or MCP reports, then check consent, SPA navigation, and unrelated application routes.</li>
        </ol>
        <p>
          First-party anti-adblock delivery improves reliability while preserving consent, DNT, and GPC.
          It remains cookieless and cannot guarantee that every blocker permits tracking. For
          consent-controlled websites, insert the script after consent using the site’s existing consent
          mechanism.
        </p>
        <h2>Available tools</h2>
        <div class="table-wrap">
          <table>
            <thead><tr><th scope="col">Tool</th><th scope="col">Use</th></tr></thead>
            <tbody>
              <tr><td><code>setup_site</code></td><td>Create or reuse a site and get installation artifacts. Accepts name, domain, timezone, allowedOrigins, retentionDays, and serverType.</td></tr>
              <tr><td><code>tracking_setup</code></td><td>Get the current installation configuration for an existing siteId. The proxy key is referenced as <code>SLIMLYTICS_PROXY_KEY</code>, not returned.</td></tr>
              <tr><td><code>list_sites</code></td><td>Find the sites your account can access.</td></tr>
              <tr><td><code>analytics_summary</code></td><td>Inspect metrics and comparisons with an explicit siteId and inclusive from/to dates.</td></tr>
              <tr><td><code>dimension_report</code></td><td>Inspect pages, referrers, countries, devices, and campaigns.</td></tr>
              <tr><td><code>marketing_brief</code></td><td>Get a completed-day marketing summary and supporting evidence.</td></tr>
              <tr><td><code>list_goals</code></td><td>List the conversion goals for a site.</td></tr>
              <tr><td><code>create_goal</code></td><td>Create or reuse a goal, such as a <code>signup</code> event, and get the code that sends the event from the website. Requires analytics:write.</td></tr>
              <tr><td><code>delete_goal</code></td><td>Delete a goal. Requires analytics:write.</td></tr>
              <tr><td><code>conversions_report</code></td><td>Conversions per goal for inclusive from/to dates, with daily rows, sources, and the most recent conversions.</td></tr>
              <tr><td><code>search_console_report</code></td><td>Read connected Search Console data with integrations:read permission. A <code>status</code> field says whether Search Console is connected, awaiting its first sync, failing, or synced, so an empty result is never mistaken for no searches.</td></tr>
            </tbody>
          </table>
        </div>
        <h2>Keep setup predictable</h2>
        <p>
          Add this instruction to your website’s <code>AGENTS.md</code> (read by Codex and Hermes) or
          <code>CLAUDE.md</code> (read by Claude Code):
        </p>
        <CodeBlock
          label="agent instructions"
          lang="md"
          code={`When asked to add analytics, use the Slimlytics MCP server.
Call setup_site with the production domain, name, timezone,
and available proxy serverType. Install both same-origin routes
and the returned script. Preserve consent, DNT, and GPC.
Verify both test URLs and a page view. Reuse the site on retries.
Keep account tokens and server ingestion keys out of browser code.
Report any deployment step that still needs operator access.`}
        />
      </div>
    </section>

    <section class="mkt-section" aria-labelledby="permissions">
      <div class="mkt-prose">
        <h2 id="permissions">Permissions and reconnecting</h2>
        <p>
          Default permissions are <code>sites:read sites:write analytics:read analytics:write</code>.
          <code>analytics:write</code> lets the agent create and delete goals; reconnect an older
          connection to grant it. Site setup also requires owner or administrator access. Read-only
          agents can request <code>sites:read analytics:read</code>; they cannot create or configure
          sites or goals.
        </p>
        <p>
          OAuth connections appear as <strong>MCP OAuth agent</strong> in your account’s API token
          settings. Revoke one there to disconnect it immediately. Access tokens last one hour and
          refresh automatically, so a connection stays active until you revoke it or after 90 days
          without use. Then reconnect with <code>/mcp</code> in Claude Code,
          <code>codex mcp login slimlytics</code>, or <code>hermes mcp login slimlytics</code>.
        </p>
        <p>
          Clients that support only static bearer tokens can use scoped personal API tokens. Keep
          account tokens, passwords, and server ingestion keys out of committed configuration and
          browser code. Collection keys in the proxy configuration grant ingestion access only.
        </p>
        <h2>Self-hosting and troubleshooting</h2>
        <p>
          Deploy the backend and frontend together, and set <code>SLIMLYTICS_BASE_URL</code> to the
          public HTTPS origin. Database migrations run at backend startup. The included Caddy
          configurations route OAuth discovery to the backend.
        </p>
        <p>
          With another proxy, route <code>/api/*</code>, <code>/.well-known/oauth-authorization-server</code>,
          and <code>/.well-known/oauth-protected-resource*</code> to the backend. Keep <code>/p/*</code>
          on the frontend for the tracker bootstrap. A 404 from OAuth discovery means the deployment or
          proxy routes need updating.
        </p>
        <p>
          From a source checkout, <code>./scripts/connect-agent.sh https://your-analytics-domain</code>
          runs the Codex connection commands. The server uses stateless Streamable HTTP; an
          unauthenticated POST advertises browser OAuth with HTTP 401. GET returns 405 because
          server-to-client SSE is not offered.
        </p>
      </div>
    </section>
  </main>
  <MarketingFooter />
</div>

<style>
  .docs-nav {
    display: flex;
    flex-wrap: wrap;
    gap: 8px 22px;
    margin-top: 26px;
  }
  .docs-nav a {
    color: var(--m-accent);
    font-weight: 600;
    text-underline-offset: 3px;
  }
  .docs-body {
    padding-top: 8px;
  }
  .client-tabs {
    position: sticky;
    top: 70px;
    z-index: 5;
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    margin: 8px 0 28px;
    padding: 6px;
    border: 1px solid var(--m-line);
    border-radius: 999px;
    background: color-mix(in srgb, var(--m-surface) 92%, transparent);
    backdrop-filter: blur(12px);
  }
  .client-tabs a {
    flex: 1 1 auto;
    padding: 9px 14px;
    border-radius: 999px;
    text-align: center;
    color: var(--m-text);
    font-weight: 600;
    font-size: 14px;
    text-decoration: none;
  }
  .client-tabs a:hover {
    background: var(--m-accent-soft);
    color: var(--m-accent);
  }
  .client {
    scroll-margin-top: 140px;
    padding: 28px 0 8px;
    border-top: 1px solid var(--m-line);
  }
  .client h3 {
    margin-top: 0;
    font-size: 22px;
  }
  blockquote {
    margin: 0 0 22px;
    padding: 20px 24px;
    border-left: 3px solid var(--m-accent);
    border-radius: 0 14px 14px 0;
    background: var(--m-surface);
    line-height: 1.7;
  }
  .prompt-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(min(100%, 320px), 1fr));
    gap: 14px;
    margin-top: 8px !important;
  }
  .prompt-grid article {
    padding: 22px;
    border: 1px solid var(--m-line);
    border-radius: 16px;
    background: var(--m-surface);
    box-shadow: var(--m-shadow);
  }
  .prompt-grid h3 {
    margin: 0 0 8px;
    font: 750 18px var(--m-display);
  }
  .prompt-grid .tools {
    margin-top: 12px;
    font-size: 13px;
  }
  .downloads {
    padding-left: 20px;
    line-height: 1.9;
  }
  .prompt-grid h4 {
    margin: 0 0 8px;
    font: 750 16px var(--m-display);
  }
  .prompt-grid p {
    margin: 0;
    color: var(--m-muted);
    font-size: 15px;
    line-height: 1.65;
  }
  .mkt-prose h2:not(:first-child) {
    margin-top: 40px;
  }
  table {
    width: 100%;
    border-collapse: collapse;
    font-size: 15px;
    line-height: 1.6;
  }
  th,
  td {
    padding: 12px;
    text-align: left;
    vertical-align: top;
    border-top: 0;
    border-bottom: 1px solid var(--m-line);
    font-size: 15px;
  }
  thead th {
    font-size: 12px;
    color: var(--m-muted);
  }
  td:first-child {
    white-space: nowrap;
  }
</style>
