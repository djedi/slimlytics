# Homepage positioning, demo and activation

The homepage leads with **“Stop checking your analytics. Start acting on them.”** It makes three
promises: decisions across a portfolio, visitor privacy, and agent workflows. Each links to a
working page.

![Homepage hero](positioning-home.png)

## Demo (`/demo`)

The demo is the dashboard's own Needs attention panel (`AttentionPanel.svelte`), answered from a
made-up portfolio instead of the API. It needs no account and makes no API request. Visitors can
change the period and order, then turn a finding into a prompt for their agent. The page doesn't run
an agent, and says so. The prompts use read-only analytics tools, not optional integrations.
For your own reports, grant `sites:read` and `analytics:read` and use sites you can access.

![Demo page](positioning-demo.png)

Sample findings live in `frontend/src/lib/marketing/demo-portfolio.ts`. The homepage preview uses the
same data. They follow the wording and thresholds in `backend/src/attention.rs`, and tests fail if
the two drift apart. `PUBLIC_DEMO_MODE=true` deployments also link to the full demo dashboard.

## Claims

Only claim what is shipped. Each entry in `positioningPillars` (`frontend/src/lib/marketing/features.ts`)
lists the docs behind it in `evidence`. Tests check that those files exist and that the backend serves
every tool the demo names. They can't judge wording, so read the linked docs before changing copy.

## Measuring activation

Slimlytics measures its own site with its own cookieless tracker:

| Step | Signal | Sent when |
| --- | --- | --- |
| Visit | page view of `/` | The homepage opens |
| Interest | page view of `/demo`; `cta_click` with `cta` | A named call to action is used, such as `home_hero_start`, `home_hero_demo`, `demo_handoff_newReferral` or `demo_start` |
| Signup page | page view of `/register` | The form opens |
| Signup | `signup` event | Registration succeeds |
| Setup | `first_site_added` event | A site is added to an empty workspace |

To see conversions, create two event goals on the Slimlytics site: `signup` and `first_site_added`.
Existing events that match are counted too. Don't exclude `/app` or `/register` in that site's path
exclusions, or these events are dropped.

The last step, a new site receiving its first event, isn't sent by the browser because the tracker
refuses private site URLs. Operators can count it in their own database:

```sql
SELECT date_trunc('week', s.created_at) AS week,
       count(*) AS sites_added,
       count(h.last_accepted_at) AS sites_receiving_data
FROM sites s LEFT JOIN collection_health h ON h.site_id = s.id
GROUP BY 1 ORDER BY 1;
```

### Privacy

- `signup` and `first_site_added` add only an event name to the standard tracker payload, not form fields or site details.
- `cta_click` sends the label written in the markup and the element type, never link text.
- Do Not Track sends nothing. Global Privacy Control removes the label. The ignore link applies.
- Shared and embedded dashboards never load the tracker.

A self-hosted copy has no matching write key, so its events are not recorded unless you point the
tracker route in the Caddyfile at your own site.

## Testing the headline

Everyone sees the new headline. This is a before-and-after test, not a random split: a split needs
either a stored assignment or visitors who see both versions, and it halves an already small sample.

1. Before release, record 28 full days of visitors to `/` and to `/register`. Both are already
   collected. `cta_click` and `signup` have no earlier baseline.
2. After release, record the next 28 full days, leaving out release day.
3. Compare `/register` visitors ÷ `/` visitors. Check referrers too, because a launch or a new
   campaign changes who arrives.
4. Treat this as a directional ratio, not a matched conversion rate: direct registration visits
   count too, and daily visitors can repeat. If traffic is sparse or the mix changed, extend
   both periods equally or call it inconclusive. Do not infer causality from this comparison.
5. Keep the headline if the rate holds or improves and `first_site_added` per `signup` doesn't fall
   in later weeks. Otherwise restore the previous one: “Private, real-time web analytics”.

## Tests

```sh
cd frontend
npm test -- --run tests/marketing-positioning.test.ts tests/activation.test.ts
npm run build
(cd e2e && npm ci && npm test -- --config marketing.config.ts --project=chrome)
```

The browser checks cover both pages in light and dark themes: text contrast (WCAG AA), heading order,
overflow from 320 to 1280 px, keyboard use, page weight, layout shift, and the real tracker's requests
behind a local proxy. `--project=chrome` uses installed Google Chrome. The `chromium`, `firefox` and
`webkit` projects need `npm run install-browsers`. These checks do not run in CI.
