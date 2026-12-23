# White-label reporting for client portfolios

Give each client portfolio its own name, logo, accent color, footer and rules about what the
client may see (#161). The branding then appears on:

- **shared dashboards**: client links, public stats pages and embedded charts ([SHARING.md](SHARING.md))
- **PDF reports and images** ([MILESTONE_REPORTS.md](MILESTONE_REPORTS.md))
- **email reports** about that portfolio ([BRIEFINGS.md](BRIEFINGS.md))

## Set up a client

1. In **All sites**, create a [group](PORTFOLIO.md) with that client's sites and select it in **Show**.
2. Choose **Client branding**.
3. Enter the **brand name** (up to 60 characters) and optionally a **footer** (160) and **accent color**.
4. Pick a **client template** (below), and whether to **mention Slimlytics to this client**.
5. **Save branding**, then add a **logo**: PNG or JPEG, up to 128 KB, 16–2048 pixels per side.

Branding belongs to you. Other members of a site can't see or use your portfolios. Another manager
of the site does see the brand name next to a link you branded, as they manage the same links.

### Client templates

| Template | Shared dashboards and PDF may show | Email adds |
| --- | --- | --- |
| Overview (default) | Visitors, page views, sessions, traffic chart | – |
| Acquisition | Overview + referrers, countries, campaigns | AI referrals |
| Full | Every shareable metric, including page paths | AI referrals, traffic records |

A link with metrics outside the template is refused. **Choosing a narrower template removes the
other metrics from links that already use the branding, permanently**: widening it later, or
removing the branding, does not bring them back. The change is refused if an active link would be
left with nothing to show.

## Use it

- **Shared dashboard**: site → **Settings** → **Read-only dashboards and embeds** → **Client
  branding**. Only portfolios that contain the site are offered. Badges cannot be branded.
- **PDF or image**: site → **Overview** → **Create shareable image or PDF** → **Client branding**.
  If the branding cannot be loaded, export is blocked instead of falling back to an unbranded file.
- **Email**: turn on **Daily briefing** or **Weekly report** in the branding panel, or **Preview** it
  first. This is separate from your own reports in Account → Email reports, with the same
  schedule, retry and time-zone rules.

Client emails go **only to your own verified account address**, for you to review and forward.
**Remove the unsubscribe line before forwarding**: anyone who has that link can turn the report off.
They leave out what is meant for you rather than the client: tracking issues, SEO tasks, the
recommended action, links to the dashboard and AI summaries.

## How clients are kept apart

- Branding applies to a link only while the site is in that portfolio **and** you are still an owner
  or admin of the site. This is checked on every view and never cached. If either stops being true, the link
  keeps working without branding, and the link list says so.
- A client email covers only the portfolio's current sites. Membership is checked when it is queued
  and again before every delivery attempt. Saving branding or changing the logo also invalidates
  queued reports. A stale email is cancelled and its content cleared.
- The database pairs portfolios, brands and reports with their owner through composite foreign
  keys, so one user's report cannot reference another user's branding.
- A shared page's response contains the brand name, color, footer and logo: no portfolio name or ID.
  A password-protected link shows none of that until it is unlocked.
- API keys limited to specific sites cannot read, edit or apply branding.

## Logo safety

The server ignores the file's name and declared type and inspects its bytes. SVG and every other format
are refused. PNG and JPEG files are checked structurally and rebuilt from the parts needed to show the
picture, dropping metadata (such as location), comments and anything appended to the file. Logos are
delivered inline (a `data:` URL, or an attachment in email), so opening a report never makes a
request that could track the reader. The browser checks the format again before showing one.

## What still says Slimlytics

White-labelling covers the report itself. These stay visible to someone who looks:

- the address of your Slimlytics server in links, and technical names in the page's source code
- the browser icon until a shared page has loaded (the title is neutral)
- the `/unsubscribe` page, and the sender address configured in `EMAIL_FROM`

There are no per-client domains or sender addresses, and email cannot be sent directly to a client.

## API

Session or API token (`sites:read` / `sites:write`), except reports, which need a session.
Portfolios you don't own answer `404`.

| Method | Path | Notes |
| --- | --- | --- |
| `GET` | `/api/portfolios/{groupId}/brand` | `{brand}`: `displayName, accentColor, footer, attribution, template, logo`, or `null`. |
| `PUT` | `/api/portfolios/{groupId}/brand` | Omitted fields keep their value; `""` clears the color or footer. |
| `DELETE` | `/api/portfolios/{groupId}/brand` | `204`. Links lose the branding; client reports are deleted. |
| `PUT`, `DELETE` | `/api/portfolios/{groupId}/brand/logo` | The request body is the image. |
| `GET` | `/api/portfolios/{groupId}/reports` | Address, availability and both schedules. |
| `PUT` | `/api/portfolios/{groupId}/reports/{daily\|weekly}` | `enabled, timezone, sendHour, weekday`. |
| `GET` | `/api/portfolios/{groupId}/reports/{daily\|weekly}/preview` | `subject, text, html`. Show `html` only in a sandboxed frame. |

Share links accept `portfolioId` on create and update; `null` removes the branding.

## Tests

```sh
cargo test --manifest-path backend/Cargo.toml --test branding       # logos, templates, email content
TEST_DATABASE_URL=postgres://… cargo test --manifest-path backend/Cargo.toml --test branding -- --include-ignored
cd frontend && npm test -- --run tests/branding.test.ts
```

The database test (disposable PostgreSQL 17 only) uses two randomly generated users and clients to
check that branding, logos, site names and numbers never cross between them.
