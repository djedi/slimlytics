/** Keep only known route names. Even exception text and URL paths can carry credentials. */
const safeSegments = new Set([
  'api', 'auth', 'login', 'register', 'me', 'app', 'sites', 'collect', 'overview',
  'pages', 'reports', 'events', 'stream', 'visitors', 'dashboard', '_app'
]);

export function sanitizeUrl(value: string): string {
  try {
    const url = new URL(value, value.startsWith('/') ? 'http://relative.invalid' : undefined);
    if (!['http:', 'https:'].includes(url.protocol)) return '[unknown]';
    return url.pathname.split('/').map(part => !part || safeSegments.has(part) ? part : '[redacted]').join('/');
  } catch {
    return '[unknown]';
  }
}
