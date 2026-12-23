// Optional first-party proxy: set SLIMLYTICS_ORIGIN (server-only) and keep the endpoint /api/collect.
const origin = process.env.SLIMLYTICS_ORIGIN;

/** @type {import('next').NextConfig} */
export default {
  async rewrites() {
    return origin ? [{ source: '/api/collect/:key', destination: `${origin}/api/collect/:key` }] : [];
  }
};
