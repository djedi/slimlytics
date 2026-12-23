# Organizing the portfolio: pins and groups

The **All sites** dashboard can be narrowed to the sites you care about right now.

## Pin a site

Use the pin button in the corner of a site card. Pinned sites always sort first, whatever
the "Sort by" choice, and the **Pinned** view shows only them. Pins are yours: teammates who
share a site never see them. Viewers can pin too.

## Groups (named portfolios)

1. Choose **New group** in the Sites toolbar.
2. Name it (for example "Clients") and tick its sites. A site may belong to several groups.
3. Save. The view switches to the new group.

Pick a group from the **Show** menu to see only its sites. The headline totals — visitors,
page views, online now, active sites — and the cards always describe the same filtered set.
Use the pencil to rename a group or change its sites, and the bin to delete it (sites are not
affected). **Ungrouped** lists sites that are in no group. Your last choice is remembered in
this browser; if that group is deleted elsewhere the view falls back to All sites.

With a group selected, **Client branding** sets up white-label links, PDFs and email reports for
it. See [WHITE_LABEL.md](WHITE_LABEL.md).

## Compare sites (table view)

Use the **Cards / Table** switch in the Sites toolbar. The choice is remembered in this browser.

The table shows one row per site in the current view (pins first):

- **Trend**: a sparkline of daily visitors. Days a site has no data for are gaps, not zeros.
- **Visitors**, **Δ Visitors** (visitors gained or lost since the comparison period),
  **Change** (percent), **Page views**.
- **Revenue**, one line per currency. Amounts in different currencies are never converted or
  added together; revenue sent without a currency appears separately as "(no currency)".
  Sorting by revenue uses the currency most sites report in.
- **Opportunity**: visitors lost since the comparison period. The column (and the cards' "Most
  visitors lost" sort) appears only when at least one site has visitors in the comparison
  period.

Click a column heading to sort; click again to reverse. Sites with no value for a column
(no comparison period, or stats that failed to load) always sort last. A site with no prior
visitors shows **No prior data** instead of a misleading 0% or infinite change, and a site
whose stats failed shows **Stats unavailable** and is left out of the totals.

The **Total** row adds up the same rows, so it matches the headline totals above it and each
site's own dashboard; revenue totals are per currency.

Above the table, **Visitors over time** overlays daily visitors for up to six sites on one
shared axis (the five busiest are selected at first). Each line has its own color and dash
pattern. Days a site lacks — for example when sites' timezones shift their calendars — are
drawn as gaps and listed below the chart.

**Show / Hide revenue** (shown only when some site has revenue) hides revenue on both cards
and the table, for example while sharing your screen. It is remembered in this browser.
Revenue is visible to everyone who can see the site, as on the site's own dashboard.

## Lost access

When you are removed from a site, or it is deleted, it disappears from your pins and groups
automatically. You can still rename or delete empty groups even after losing your last site.
If pins and groups fail to load the
dashboard shows all sites with a short notice. Dashboard refreshes retry automatically. If a later
refresh fails, the last loaded view and any open editor stay in place.

## API

See the "Portfolio" section of [API.md](API.md).

## Tests

```sh
# Backend (disposable database only)
TEST_DATABASE_URL=postgres://… cargo test --manifest-path backend/Cargo.toml --test portfolio -- --ignored
TEST_DATABASE_URL=postgres://… cargo test --manifest-path backend/Cargo.toml --test portfolio_comparison -- --ignored
# Frontend
cd frontend && npx vitest run tests/portfolio.test.ts tests/portfolio-comparison.test.ts tests/workspace-route.test.ts
```
