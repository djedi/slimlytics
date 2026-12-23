'use client';

import { useState } from 'react';
import { setConsent } from './slimlytics';

export function ConsentBanner() {
  const [answered, setAnswered] = useState(process.env.NEXT_PUBLIC_SLIMLYTICS_REQUIRE_CONSENT !== 'true');
  if (answered) return null;
  const answer = (granted: boolean) => {
    setConsent(granted);
    setAnswered(true);
  };
  return (
    <aside role="dialog" aria-label="Analytics consent">
      <p>May we count this visit with cookieless analytics?</p>
      <button type="button" onClick={() => answer(true)}>Allow</button>
      <button type="button" onClick={() => answer(false)}>Decline</button>
    </aside>
  );
}
