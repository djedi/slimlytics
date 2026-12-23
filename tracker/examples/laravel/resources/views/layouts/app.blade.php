<!DOCTYPE html>
<html lang="{{ str_replace('_', '-', app()->getLocale()) }}">
<head>
    <meta charset="utf-8">
    <meta name="viewport" content="width=device-width, initial-scale=1">
    <title>{{ $title ?? 'Slimlytics Laravel example' }}</title>
    @include('partials.slimlytics')
    @vite(['resources/js/app.js'])
</head>
<body>
    <nav>
        <a href="{{ route('home') }}">Home</a>
        <a href="{{ route('pricing') }}">Pricing</a>
    </nav>

    <main>
        @yield('content')
    </main>

    @if (config('services.slimlytics.require_consent'))
        <aside id="consent-banner">
            <p>Allow cookieless, privacy-friendly analytics?</p>
            <button type="button" data-slimlytics-consent="granted">Allow</button>
            <button type="button" data-slimlytics-consent="denied">Decline</button>
        </aside>
    @endif
</body>
</html>
