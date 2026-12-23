'use client';

import { track } from '../slimlytics';

export default function Pricing() {
  return (
    <>
      <h1>Pricing</h1>
      <button type="button" onClick={() => track('signup_click', { plan: 'pro' })}>Start trial</button>
    </>
  );
}
