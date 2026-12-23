<?php

// Merge the `slimlytics` entry into your app's config/services.php.
// Only public, browser-safe settings belong here: the write key is designed to be public.
// Never add a Slimlytics API token; anything in this entry is rendered into every page.

$key = trim((string) env('SLIMLYTICS_WRITE_KEY', ''));
$endpoint = (string) env('SLIMLYTICS_ENDPOINT', '/api/collect');
// Reject credentials before rendering HTML, not just before sending the first event.
$safeEndpoint = preg_match('~^(?:https?://[^/]+|/(?!/))~i', $endpoint)
    && !preg_match('~[@?#\\\\\s]|slyt_|slrt_~i', $endpoint);

return [

    'slimlytics' => [
        'write_key' => preg_match('/^[a-f0-9]{8}(?:-[a-f0-9]{4}){3}-[a-f0-9]{12}$/iD', $key) ? $key : '',
        'endpoint' => $safeEndpoint ? $endpoint : '',
        'require_consent' => (bool) env('SLIMLYTICS_REQUIRE_CONSENT', false),
        'disabled' => !$safeEndpoint || (bool) env('SLIMLYTICS_DISABLED', false),
    ],

];
