# Daily briefings and weekly email reports

Slimlytics can email you a short summary of up to 25 sites you belong to (alphabetically): a **daily briefing** about
yesterday, and/or a **weekly report** about the last seven days. Both are **opt-in and personal**:
no report is sent until you turn one on, and each goes only to your own account address.
For branded reports about one client's sites, see [WHITE_LABEL.md](WHITE_LABEL.md).

Each email contains, in plain text:

| Section | What it shows |
| --- | --- |
| Top action | The single most useful next step: fix broken tracking, else the largest open SEO task, else investigate a page-view drop of 20% or more (on ≥50 previous views). |
| Portfolio | Total page views and visitors with the change against the previous period, then each site (up to 25; the rest are counted). |
| Records | A site whose best day in the period beats every day in the previous year (needs ≥14 days of history). |
| Tracking issues | The same outage assessment as the site's tracking-health panel and the *All sites* attention list. |
| SEO opportunities | The top open (or expired-snooze) SEO tasks by potential clicks. |
| AI referrals | Visitors from AI assistants (ChatGPT, Perplexity, Claude, Gemini, …) using the dashboard's channel rules. |

The text is **deterministic**: the same data always produces the same email.

If any included site lacks a full prior period because tracking started recently or retention removed history, the portfolio comparison is unavailable. Affected sites cannot trigger a traffic-drop action. Missing prior metrics are null in AI input.

## Setting up

In Account → Email reports, choose **Send verification code** and enter the six digits from your account inbox. Choose **Verify email** before opting in. Verification alone does not enable reports. Only the latest code works, for 15 minutes and up to five attempts. Requests are limited to three per account per 15 minutes, including SMTP failures. Request a new code if delivery fails.

Open **Account → Email reports**:

* Tick **Daily briefing** or **Weekly report**. The first opt-in uses your browser's time zone; the
  schedule shows *Use &lt;zone&gt;* if your browser's zone later differs.
* Choose the local **Time** (hour) and, for weekly reports, the **Day**.
* **Preview** shows the deterministic report for the saved time zone (UTC before setup), with a placeholder unsubscribe link. It never calls the AI endpoint.
* **Recent emails** lists deliveries with their status; failed ones have **Retry**.

The server operator must configure email (below); otherwise the toggles are disabled with an
explanation.

## Time zones and daylight saving

Schedules are stored as a local hour (and ISO weekday) in an IANA time zone, and the next send is
recomputed after every run, so the wall-clock time is kept across DST changes:

* A local time skipped by a spring-forward change (e.g. 02:00 in `America/Denver` on 8 March 2026)
  is sent at the first valid time after it (03:00).
* A local time that happens twice (01:00 on 1 November 2026) is sent once, at the first occurrence.
* Each email is keyed by subscription and period (`daily:2026-12-20`), so the repeated hour,
  overlapping workers or restarts cannot queue the same period twice.

The window ends on the latest date complete in your time zone and every included site's
zone. At 08:00 Monday in Auckland, Sunday can still be underway in Los Angeles, so a
portfolio including that site reports through Saturday. Weekly reports cover seven days
ending on that same date by default. If a cross-zone DST change leaves six or eight
complete dates since the previous weekly report, the email covers those dates exactly
once and compares them with an equally long preceding period. Weekly visitors are distinct human visitor IDs per site over
that window, not summed daily counts. Preview shows the latest complete period. If a
cross-zone DST change completes two dates between daily sends, both dates are queued
separately during continuous opt-in. Editing preferences keeps this coverage;
turning reports off and back on starts a new coverage period.
New emails wait for a successful rollup transaction started at or after the scheduled time.
This normally adds up to one five-minute refresh cycle plus processing time. A failed refresh
does not advance the scheduling clock or block delivery retries.

## Unsubscribe

Every email has a `List-Unsubscribe` header with `List-Unsubscribe-Post: List-Unsubscribe=One-Click`
(RFC 8058), so mail clients can unsubscribe in one click, plus a link to `/unsubscribe` that asks
for confirmation (link scanners cannot unsubscribe you by opening it). The token is an HMAC-signed
subscription id; it can only turn off that one email, needs no sign-in and reveals nothing else.
Unsubscribing cancels anything still queued for it. Turn it back on any time from your account.

## Delivery and retries

Emails are rendered once and stored in `briefing_deliveries` before sending, so retries resend
exactly the same content. A worker runs every minute: it claims due subscriptions with a
15-minute lease (a crash simply retries later), queues the email, and sets the next run. Delivery
uses the same lease and backoff as alert notifications — retries after 1, 4, 16, 64 and 256 minutes
(capped at 6 h), then `failed` after 6 attempts; **Retry** (or the API) requeues it. Deliveries are
cancelled if the subscription is turned off or the account is disabled. Messages share a stable
`Message-ID` per delivery. SMTP is at-least-once: a crash after acceptance but before
recording success can cause a duplicate. Delivered and cancelled bodies are cleared;
failed bodies remain available for manual retry until cancellation or successful delivery.

## Privacy

* Opt-in; one user's settings and emails are never visible to another (other users' deliveries are
  reported as not found).
* Emails contain only aggregates (counts, changes, SEO task text) for sites you are a member of when
  the email is built. Delivery rechecks all included memberships, cancelling stale retries after removal. No visitor identifiers,
  IP addresses or form values are included.
* Site names are cleaned of control characters, so they cannot inject headers or lines.
* **AI summaries are a second opt-in**, available only when the operator configures an endpoint.
  The summarizer receives only numbers, with sites labelled *Site 1*, *Site 2*… — no site names,
  domains, paths, search queries, dates, emails or ids. **Preview** shows exactly this input under
  *What an AI summary would receive*. The summary is appended below the figures and labelled; if the
  service fails, the deterministic email is sent unchanged.

## Operator configuration

| Variable | Meaning |
| --- | --- |
| `SMTP_URL` | `smtp://host:port` (plain; for a local relay or mail sink) or `smtps://user:password@host:465` (implicit TLS, Mozilla root store). Credentials over plain SMTP are refused unless the host is loopback. Percent-encode special characters. |
| `EMAIL_FROM` | Sender address, e.g. `reports@analytics.example.com`. Required with `SMTP_URL`. |
| `BRIEFING_AI_URL` | Optional HTTPS endpoint (HTTP only on loopback). Receives `POST {"input": …}` and must reply `{"summary": "…"}` within 20 s. Summaries are cleaned to plain text, ≤12 lines and ≤1,200 characters. |
| `BRIEFING_AI_TOKEN` | Optional bearer token for that endpoint. |

Links in emails use `SLIMLYTICS_BASE_URL`.

For local testing, point `SMTP_URL` at a mail sink such as Mailpit (`smtp://127.0.0.1:1025`).

## API

Session only (API tokens receive `403`).

* `GET /api/account/briefings` — `{ email, emailVerified, emailAvailable, aiAvailable, subscriptions[], deliveries[] }`.
* `POST /api/account/briefings/verification` — `{}` sends a code; `{"code":"012345"}` verifies it. Returns `{ verified }`.
* `PUT /api/account/briefings/{daily|weekly}` — `{ enabled, timezone, sendHour, weekday, aiSummary }`;
  omitted fields keep their values. Returns the subscription with `nextRunAt`.
* `GET /api/account/briefings/{daily|weekly}/preview` — `{ subject, text, aiInput, period }`.
* `POST /api/account/briefings/deliveries/{id}/retry` — requeue a `failed` email.
* `POST /api/briefings/unsubscribe?token=…` — public one-click unsubscribe.

## Testing

```sh
cargo test --manifest-path backend/Cargo.toml --lib briefings   # schedule/DST, content, privacy, tokens, SMTP mail sink
TEST_DATABASE_URL=postgres://… cargo test --manifest-path backend/Cargo.toml --test briefings -- --include-ignored
cd frontend && npx vitest run tests/briefings.test.ts
```

The unit tests deliver through an in-process SMTP mail sink (including a rejected recipient); the
integration test uses a disposable database with generated users, passwords and sites, fake mailer
and summarizer, and a real SMTP conversation with a local sink.
