<?php
// Run standalone with php check-config.php. Never loads the application's .env.
function env($name, $default) {
    global $fixture;
    return $fixture[$name] ?? $default;
}

$key = '01234567-89ab-4def-8123-0123456789ab';
foreach (['/api/collect', 'https://example.test/api/collect', 'https://user:pass@example.test', '/collect?token=x', '//example.test', '/a b', '/a\\b'] as $i => $url) {
    $fixture = ['SLIMLYTICS_WRITE_KEY' => $i === 0 ? 'slyt_fixture' : $key, 'SLIMLYTICS_ENDPOINT' => $url];
    $config = (static fn () => require __DIR__.'/config/services.php')()['slimlytics'];
    if ($config['write_key'] !== ($i === 0 ? '' : $key) || $config['disabled'] !== ($i >= 2)
        || $config['endpoint'] !== ($i >= 2 ? '' : $url)) {
        throw new RuntimeException("Unexpected public settings for case $i");
    }
}
echo "Public settings checks passed.\n";
