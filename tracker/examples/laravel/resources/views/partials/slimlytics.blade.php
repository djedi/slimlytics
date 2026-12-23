{{-- Public Slimlytics settings for resources/js/app.js. {{ }} escapes every value. --}}
<meta name="slimlytics-write-key" content="{{ config('services.slimlytics.write_key') }}">
<meta name="slimlytics-endpoint" content="{{ config('services.slimlytics.endpoint') }}">
<meta name="slimlytics-require-consent" content="{{ config('services.slimlytics.require_consent') ? 'true' : 'false' }}">
<meta name="slimlytics-disabled" content="{{ config('services.slimlytics.disabled') ? 'true' : 'false' }}">
