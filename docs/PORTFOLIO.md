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
# Frontend
cd frontend && npx vitest run tests/portfolio.test.ts
```
