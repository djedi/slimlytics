# Automatic events

The tracker (1.3.0+) can record common interactions without custom code. Each kind is a separate
opt-in and **off** by default. Upgrade note: to retain pre-1.3 outbound and download tracking,
add `data-auto-events="outbound,downloads"` or set both keys to `true` in `autoEvents`.
Pageviews remain automatic but no longer include document titles. Real-user Core Web Vitals
(`web_vital`) are a separate, sampled opt-in; see [WEB_VITALS.md](WEB_VITALS.md).

| Key | Event name | Properties | Notes |
| --- | --- | --- | --- |
| `outbound` | `outbound` | `url` | Clicks on `http(s)` links to another origin. When both options are enabled, matching files count only as downloads. |
| `downloads` | `download` | `url`, `extension` | Links whose file extension is in `downloadExtensions` (PDF, ZIP, CSV, Office files, DMG, EXE, MP3, MP4 by default). |
| `forms` | `form_submit` | `form`, `method`, `action` | Uses the form's `id` or `name`, honoring the submit button's `formmethod`, `formaction` and ignore marker. Repeat submits of the same form within 2 s are ignored. |
| `scroll` | `scroll_depth` | `depth` | Each threshold in `scrollThresholds` (default 25, 50, 75, 100) once per page. |
| `cta` | `cta_click` | `cta`, `element` | Only elements marked `data-slimlytics-cta="name"`; `cta` is that attribute value. |
| `errors` | `js_error` | `kind`, `message`, `source`, `line`, `column` | Uncaught errors and unhandled rejections; at most 5 distinct errors per page. |
| `notFound` | `404` | `path` | See [404 pages](#404-pages). |
| `video` | `video` | `action`, `progress`, `src`, `duration` | `<video>` play (once), 25/50/75% progress (once each) and completion. |

## Enabling

First-party proxy install (for a direct install also supply `data-write-key` and `data-endpoint`):

```html
<script async src="/your-tracker.js" data-auto-events="forms,scroll,cta,errors,notFound,video"
        data-scroll-thresholds="50,90"></script>
```

`data-auto-events` is a comma-separated list; omit a key to leave it off. Unknown
keys are ignored. The dashboard's **Anti-adblock tracking → Add the tracking code** step has a
checkbox for each kind and generates this attribute for you.

JavaScript:

```js
Slimlytics.init({
  writeKey: 'your-site-write-key',
  autoEvents: { forms: true, scroll: true, errors: true, notFound: true, outbound: false },
  scrollThresholds: [50, 90]
});
```

Explicit opt-ins work even with `autoTrack: false` (no automatic pageviews); with `autoTrack: false`
outbound and download tracking are off unless enabled explicitly.

## 404 pages

With `notFound` enabled, mark your error page:

```html
<meta name="slimlytics-status" content="404">
```

The tracker checks the initial document and explicit `page()` calls. On SPA navigation, insert or
update the marker in `<head>` when the destination renders. An unchanged marker from the previous
view is not a new 404. If your router reuses the same marker across consecutive missing pages,
call `Slimlytics.notFound()` (or `tracker.notFound()`) once per destination when
rendering the not-found view. Duplicate reports are ignored. `404` events feed the existing **404 spike** alert
(`notFoundSpike`, see [ALERTS.md](ALERTS.md)).

## Privacy guarantees

- **No form values or DOM text.** Forms are identified only by their `id`/`name` attribute; inputs
  are never read. Links are described by URL only (link text is no longer sent); CTAs by the
  author-set attribute.
- **URLs.** Event properties exclude credentials, queries, fragments and non-HTTP(S) schemes.
  The tracker skips collection on paths with encoded characters, segments longer than 32 characters
  or common credential routes (reset, invite, auth, token, etc.) and reduces such link targets
  to `/`. Pageviews retain the five standard UTM fields for
  attribution outside GPC. Use only public routing slugs, campaign tags and static form/CTA
  identifiers (letters, digits, `_`, `-`, up to 80 characters). Do not install on private URLs
  or put personal data in identifiers: arbitrary short slugs cannot be distinguished from names.
- **Sanitized errors.** Only known exception classes (otherwise `Error`) are sent as `message`.
  No exception text, stack, or rejection contents are transmitted.
- **Small payloads.** Every automatic property string is capped (200 characters; labels 80), and
  the collector still rejects properties over 16 KiB.
- **Server allowlist.** The event names above are reserved: the collector keeps only the listed
  properties, with the types and ranges above, and drops everything else, so an outdated or
  modified tracker cannot store extra data. Other event names are unaffected.
- **Consent first.** Automatic events go through the same queue as pageviews, so consent denial,
  DNT, GPC `deny`, `#slimlytics-ignore` and `data-slimlytics-ignore` (on the element or any
  ancestor) all apply. GPC `reduce` sends the event name with no properties. Set `data-consent="denied"` before loading and call `Slimlytics.consent(true)` only after consent.

## SPA behaviour

Listeners are attached once per tracker, never per navigation. Pageviews are recorded only when the
fragment-free URL changes, so routers that push then replace the same URL, re-push it, or change
only the hash record one pageview. Scroll thresholds, the 404 marker and the error cap reset for
each new page.
