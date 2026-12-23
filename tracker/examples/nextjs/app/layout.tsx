import Link from 'next/link';
import type { ReactNode } from 'react';
import { ConsentBanner } from './consent-banner';
import { SlimlyticsAnalytics } from './slimlytics';

export const metadata = { title: 'Slimlytics Next.js example' };

export default function RootLayout({ children }: { children: ReactNode }) {
  return (
    <html lang="en">
      <body>
        <nav>
          <Link href="/">Home</Link> · <Link href="/pricing?plan=pro">Pricing</Link>
        </nav>
        <main>{children}</main>
        <ConsentBanner />
        <SlimlyticsAnalytics />
      </body>
    </html>
  );
}
