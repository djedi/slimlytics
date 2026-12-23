# Slimlytics Django example

Two pages, a base template with `{% slimlytics %}`, one optional custom event and a consent panel that
remembers the visitor's answer. No database and no JavaScript build.

```sh
cd tracker && npm ci && npm run build     # builds the static script into tracker/django
cd examples/django
python3 -m venv .venv && . .venv/bin/activate
pip install ../../django
export SLIMLYTICS_WRITE_KEY='replace-with-public-site-uuid'
export SLIMLYTICS_ENDPOINT=http://localhost:8080/api/collect
python manage.py check && python manage.py runserver
```

Allow `http://127.0.0.1:8000` in site settings. Open it, then click **Pricing** and **Home**: the Network
panel shows one `/api/collect/…` page view per page. **Start trial** sends `signup_click` within five
seconds. Run `slimlytics.status()` in the console for diagnostics. Restart with
`SLIMLYTICS_REQUIRE_CONSENT=true` to try the consent panel, or `SLIMLYTICS_DISABLED=true` to turn
collection off.

Test with `python manage.py test`. See [docs/DJANGO.md](../../../docs/DJANGO.md) for the full guide.
