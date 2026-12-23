# Slimlytics Laravel example

The Slimlytics files to overlay on a fresh Laravel app: public config, a Blade partial, a layout with an
optional consent banner, two routes, a custom event and the Vite entry.

```sh
cd tracker && npm ci && npm run build      # builds the local package this example links to
composer create-project laravel/laravel /tmp/slimlytics-laravel
cp -R examples/laravel/resources examples/laravel/routes /tmp/slimlytics-laravel/
# Fresh disposable app only: replace its default services config with the example.
cp examples/laravel/config/services.php /tmp/slimlytics-laravel/config/services.php
# Append examples/laravel/.env.example to the app's .env and fill in the public site UUID and collector URL.
TRACKER="$PWD" && cd /tmp/slimlytics-laravel
npm install "$TRACKER" && npm run build && php artisan serve
```

Allow http://127.0.0.1:8000 in site settings. Open it, then click **Pricing** and **Home**. After the
five-second batch interval inspect the `/api/collect/…` payloads: one page event per page. **Start trial**
sends a `signup_click` event. Run `slimlytics.status()` in the console for diagnostics. See
[docs/LARAVEL.md](../../../docs/LARAVEL.md) for the full guide.
