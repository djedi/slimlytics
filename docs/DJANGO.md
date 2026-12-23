# Django integration

`slimlytics_django` is a small Django app: a `SLIMLYTICS` setting, a `{% slimlytics %}` template tag, system
checks and one static script. It needs no JavaScript bundler, middleware, models or migrations. It records
every full page load and, when the site uses htmx or Hotwire Turbo, every client-side navigation once. The
script reuses the router core behind the [Next.js](NEXTJS.md) and [Laravel](LARAVEL.md) integrations, so
deduplication, consent, disabling and diagnostics behave the same way. A minimal runnable project lives in
[`tracker/examples/django`](../tracker/examples/django).

Requires Python 3.10+ and Django 5.2+.

## Install

1. In Slimlytics, add the site, then add your Django origin (for example `https://example.com`) to **Settings → Allowed origins**.
2. Copy the site **write key** (a UUID) from Settings.
3. Build the unreleased app from this checkout and install it in your project's environment:

   ```sh
   cd tracker && npm ci && npm run build   # writes the static script into tracker/django
   pip install /path/to/tracker/django
   ```

4. In `settings.py`:

   ```python
   import os

   INSTALLED_APPS = [
       # ...
       "django.contrib.staticfiles",
       "slimlytics_django",
   ]

   SLIMLYTICS = {
       "WRITE_KEY": os.environ.get("SLIMLYTICS_WRITE_KEY", ""),
       "ENDPOINT": "https://analytics.example.com/api/collect",
       "DISABLED": DEBUG,
   }
   ```

5. In the `<head>` of your base template:

   ```django
   {% load slimlytics %}
   {% slimlytics %}
   ```

6. Run `python manage.py check`, then `collectstatic` as part of your usual deployment. Remove any existing tracker `<script>`.

### Options

| Key | Default | Meaning |
| --- | --- | --- |
| `WRITE_KEY` | `""` | Public site write key |
| `ENDPOINT` | `"/api/collect"` | Public HTTP(S) URL or root-relative path; no credentials, query or fragment |
| `APPEND_WRITE_KEY` | `True` | Set `False` for an exact [first-party beacon path](FIRST_PARTY_PROXY.md) |
| `REQUIRE_CONSENT` | `False` | Start without collection until `slimlytics.consent('granted')` |
| `DISABLED` | `False` | Send nothing |
| `GPC_MODE` | `None` | `"reduce"` (the tracker default) or `"deny"` under Global Privacy Control |

Flags must be real booleans; convert environment strings yourself. Any invalid or unknown option
disables collection instead of guessing, so a misspelled `REQUIRE_CONSENT` cannot collect without consent.

### Content Security Policy

The tag emits no inline script. Allow your static origin in `script-src` and the analytics origin in
`connect-src`. For a nonce-based policy pass the nonce: `{% slimlytics nonce=csp_nonce %}` with Django 6's
`django.template.context_processors.csp`, or `nonce=request.csp_nonce` with django-csp.

## What it records

* **First page:** one page view for every full page load, sent immediately.
* **Navigation:** one page view per `htmx:pushedIntoHistory` (`hx-boost`, `hx-push-url`),
  `htmx:historyRestore` (Back/Forward) or `turbo:load` with a distinct path + query. Turbo's event on initial load, fragment-only
  changes and repeats of the same URL are skipped. `hx-replace-url` is not counted: it refines the current
  screen, for example live search. Rendering the tag twice still starts one tracker.
* **Custom events (optional):** from any script loaded with `defer` after the tag:

  ```js
  window.slimlytics?.event('signup_click', { plan: 'pro' });
  ```

* URL query strings are dropped except validated `utm_*` values, and form values are never captured. Paths
  that look sensitive are not sent at all, including Django's
  `/accounts/reset/<uid>/<token>/`.

## Consent and disabling

With `REQUIRE_CONSENT`, nothing is sent until `slimlytics.consent('granted')`, which counts the current page
once. `slimlytics.consent('denied')` stops collection and drops queued events. Each Django page is a new
document that starts without consent again, so remember the visitor's answer. The example's
[`site.js`](../tracker/examples/django/demo/static/demo/site.js) keeps it in `localStorage`, reapplies it on each
page and lets the visitor change it. Open tabs and pages restored from the back/forward cache recheck
the saved choice so withdrawal takes effect there too. It sets no cookie.

`DISABLED` installs no navigation listeners and sends nothing. Do Not Track and `#slimlytics-ignore` also suppress
collection. Global Privacy Control defaults to reduced collection without custom properties.

## Installation diagnostics

`python manage.py check` (also run by `runserver`, `migrate` and `test`) reports, without printing values:

| ID | Meaning |
| --- | --- |
| `slimlytics.E001` | `WRITE_KEY` is a private credential; it is never rendered |
| `slimlytics.E002` | `WRITE_KEY` is not a UUID |
| `slimlytics.E003` | `ENDPOINT` is not a safe public URL or path |
| `slimlytics.E004` | A flag is not `True` or `False` |
| `slimlytics.E005` | `GPC_MODE` is not `"reduce"` or `"deny"` |
| `slimlytics.E006` | Unknown option |
| `slimlytics.E007` | `SLIMLYTICS` is not a dictionary |
| `slimlytics.W001` | No write key while collection is enabled |
| `slimlytics.W002` | The static script was not built or cannot be found |

Errors stop management commands, as for any Django check. In the browser console, `slimlytics.status()`
gives a one-line result and `slimlytics.diagnostics()` the details: status and reason (such as
`missingWriteKey` or `duplicateInstall`), consent, counts and the last four characters of the key. Neither
makes a network call. If `slimlytics` is undefined, the script did not load; check the Network panel. Then
run **Settings → Collection → Installation check** ([TRACKING_HEALTH.md](TRACKING_HEALTH.md)).

## Credentials

The write key is public: it only accepts events for allowed origins. Everything in `SLIMLYTICS` is meant for
public HTML, so keep API tokens in a separate setting (for example `SLIMLYTICS_API_TOKEN`) used only by Python
code such as [server ingestion](SERVER_INGESTION.md). The app rejects known token prefixes and
unknown options, but it cannot recognise every secret. A first-party proxy must strip cookies and
`Authorization` headers before forwarding.

## Platform limits

* Browser only. API views, Celery tasks, management commands and visitors without JavaScript are not tracked;
  use [server ingestion](SERVER_INGESTION.md).
* Only templates that render the tag are tracked. The Django admin is not, unless you add it there.
* The tracker skips paths with encoded characters or a segment longer than 32 characters. Django's
  `SlugField` allows 50, so pages with long or Unicode slugs are not counted.
* Pages restored from the browser's back/forward cache are not counted again.
* htmx event names are those of htmx 1.9 and 2. Other client-side routers are not observed.
* The tag is for Django templates; no Jinja2 extension is included.
* With `ManifestStaticFilesStorage`, a script missing from the manifest raises an error at render time, like
  any other static file. Check `W002` before `collectstatic`.
* The Slimlytics installation check reads served HTML and does not recognise this static script, so its
  `scriptTag` check can fail on a working site. Confirm with the `ingestion` check or the Network panel.
* No PyPI or npm publication is part of this change.

## Testing

```sh
cd tracker
npm test -- --run tests/django.test.ts tests/django-example.test.ts
npm run check && npm run build
pip install ./django
(cd django && python -m django test --settings tests.settings)
(cd examples/django && python manage.py test)
cd ../frontend && npm test -- --run tests/django-docs.test.ts
```

The Node suite runs the built script on whole pages in jsdom, with htmx and Turbo events simulated and the
template tag emulated. The Python suites render the real tag and run the system checks; the
`Django integration` workflow runs them on Django 5.2 and 6.0.
