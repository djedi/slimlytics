# Privacy model

Slimlytics is cookieless by default and designed to answer site-analytics questions without building cross-site identity profiles.

## Default behavior

- No cross-site tracking
- No device fingerprinting
- No form-field capture
- No session replay
- [Heatmaps](HEATMAPS.md) are off by default and only for public pages a site lists: sampled, coarse click and scroll counts per day, without page content or visitor identifiers, never collected with Global Privacy Control, hidden below minimum counts and deleted after at most 90 days
- Visitor identifiers are site-scoped and derived from privacy-reduced inputs with a rotating server secret
- Visitor identifiers are replaced at every UTC midnight and never linked, so [return cohorts](RETENTION_COHORTS.md) cover a single day, leave out visitors with Global Privacy Control, and report retention across days as unavailable
- Sensitive query parameters are removed before URLs are stored
- Do Not Track stops collection by default
- Global Privacy Control defaults to privacy-reduced collection: no title, custom properties, region, or city
- Collection can be disabled until the host application grants consent
- Automation detection uses no fingerprint: the tracker sends a single `navigator.webdriver` boolean, and only when it is true. The flag is not kept as a field or combined with other device characteristics; the event is recorded as automated traffic with the reason `webdriver`, excluded from visitor reports, and never used to identify or profile a visitor. A server-side job likewise records visitor-days that browse like crawlers as automated (reason `rapid`), using only the page-view timing, paths, and referrers already collected, and browser events whose user agent names no browser or operating system are recorded with the reason `unparseable-ua`
- The optional "ignore my visits" flag lives only in the site owner's own browser `localStorage`, is written only when the owner opens a `#slimlytics-ignore` link, and is never sent anywhere

## Sensitive URL data

The collector strips common secret and identity parameters, including names containing:

- email
- password/passwd
- token
- auth
- session
- key/api_key
- code

Site owners should avoid putting personal or secret data into URLs at all. Configure an allowlist when a site uses unusual parameters.

## IP handling

Raw addresses are used only transiently for abuse controls, crawler-network classification, and coarse location derivation when enabled. Persisted visitor identifiers must be one-way, site-scoped, and rotated. Application logs must not include raw authorization tokens, passwords, full IP addresses, or unredacted collector payloads.

Server-side ingestion follows the same rule: a supplied access-log IP is used transiently for classification, optional GeoIP, and rotating HMAC identifiers, then discarded. Server ingestion is marked separately from browser collection and accepts only bounded request metadata and the same flat, size-limited event properties as browser collection for the configured site domain. Callers must not send events for visitors who opted out through consent, DNT, or GPC.

Trusted edge location headers or an optional local GeoIP database can populate country, continent, region, and city. Region and city are discarded when Global Privacy Control is active. Slimlytics never stores coordinates. The default database is DB-IP City Lite (CC BY 4.0, "IP Geolocation by DB-IP"), downloaded with `make geoip`; lookups run locally and never send visitor IPs to a third party.

## Data rights and retention

Site owners can configure retention, export site data, delete site data, and delete an anonymous visitor’s events. Retention jobs should run regularly and report failures through operational monitoring.

## Consent integration

Initialize the tracker with collection disabled when consent is legally or contractually required. Call the tracker consent API only after the user grants analytics consent. Revocation stops new events immediately; deleting prior data is a separate server-side operation.

## Connected services

Google Search Console is optional and requests the `webmasters` and `siteverification` scopes: Search Console access to read search performance and, when the user asks, add the site as a domain property; Site Verification access to verify that property after the user publishes the DNS TXT record Google issues. Slimlytics never adds or verifies a property on its own. Refresh tokens are encrypted with the deployment's integration key. Disconnecting deletes the token and all cached Search Console metrics for that site.

Bing Webmaster Tools is optional. The site owner either signs in with Bing (when the deployment has registered a Bing OAuth client), which gives Slimlytics a refresh token with the `webmaster.manage` scope, or pastes an API key generated in Bing Webmaster Tools. Either credential is encrypted with the same integration key, sent only to Bing, and used only to read query, page, and traffic statistics for the matching site and, when the owner asks, to add the site's domain to their Bing account and verify it. Disconnecting deletes the credential and all cached Bing metrics for that site; revoke the key or the app's access in Bing Webmaster Tools to invalidate it there too.

Porkbun DNS automation is optional and per user. The user's Porkbun API key and secret key are encrypted with the same integration key, checked once with Porkbun's ping, and then used only when that user adds a site to Google Search Console or Bing: Slimlytics looks up which of the user's Porkbun domains holds the site and creates that one verification record (a TXT for Google, a CNAME for Bing). It never edits or deletes records, and other members of a site never use someone else's keys. Disconnecting deletes both keys; revoke the key at porkbun.com to invalidate it there too.

Scheduled-report webhook URLs and delivery outcomes are stored as site configuration. Payloads contain aggregate marketing evidence, not raw IP addresses or form values. Webhook bodies are signed, redirects are refused, and private network destinations are blocked.
