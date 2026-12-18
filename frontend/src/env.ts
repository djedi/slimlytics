import { defineEnvVars } from '@sveltejs/kit/env';

// Read at runtime and optional: the API base falls back to /api and demo mode defaults to off.
export const variables = defineEnvVars({
	PUBLIC_DEMO_MODE: { public: true, schema: (input) => input },
	PUBLIC_API_BASE_URL: { public: true, schema: (input) => input }
});
