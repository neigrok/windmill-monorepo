// The settings home, in the account chrome shared with /connect. Signed in it is the account's; signed out it opens on the
// browser's own copy, with the product sections that run on it and a way to sign in for the rest. A lapsed session's page,
// signed out over a copy that is still the account's, holds the way to sign in alone. An address that names a product
// (`/app/settings#roadmap`) opens the page on that product's sections.

import React, { Suspense, useEffect, useState } from 'react';
import { AccountChrome } from '../account/AccountChrome.jsx';
import { useAuth } from '../auth/AuthProvider.jsx';
import { useSignInDoor } from '../auth/SignInDoor.jsx';
import { PRODUCTS } from '../products.js';
import { readNavigation } from '../navigation.js';
import { Button } from '../../design-system';
import { ProfileSection } from './ProfileSection.jsx';
import { PlanSection } from './PlanSection.jsx';
import { AllowanceSection } from './AllowanceSection.jsx';
import { ConnectedToolsSection } from './ConnectedToolsSection.jsx';
import { ApiKeysSection } from './ApiKeysSection.jsx';
import { SessionsSection } from './SessionsSection.jsx';
import { FeedbackSection } from './FeedbackSection.jsx';
import { CloseAccountSection } from './CloseAccountSection.jsx';
import { SettingsToasts, useSettingsSeat } from './Section.jsx';
import { t } from '../i18n/settings/index.js';

// `main` sits in the product zone after the account identity; `data` renders last, beside the account's own close.
// Over the browser's own copy, the page keeps that order and holds only the sections a product lists as `signedOut`: those
// that run on it. Each product's sections in a zone stand together under its id.
const RUN_SIGNED_OUT = new Set(PRODUCTS.flatMap((product) => product.settingsSections?.signedOut ?? []));

function ProductSections({ zone, signedOut = false }) {
  return (
    <Suspense fallback={null}>
      {PRODUCTS.map((product) => {
        const sections = (product.settingsSections?.[zone] ?? []).filter((Section) => !signedOut || RUN_SIGNED_OUT.has(Section));
        return sections.length > 0 && (
          <div key={product.id} data-settings-product={product.id}>
            {sections.map((Section, i) => <Section key={i} />)}
          </div>
        );
      })}
    </Suspense>
  );
}

// The page named a product (`/app/settings#roadmap`) brings that product's own first section into view once it has drawn,
// and stops: its later sections, as its export, may draw first, and are no landing. Where the first never draws, the page
// lands on the first that has after two seconds. A person who scrolls, touches or types first is left where they are.
const LANDING_WAIT_MS = 2000;

function useProductLanding() {
  const [product] = useState(() => readNavigation().hash.slice(1));
  useEffect(() => {
    if (!product) return undefined;
    const groups = () => [...document.querySelectorAll(`[data-settings-product="${CSS.escape(product)}"]`)];
    const own = () => {
      const first = groups()[0];
      return first?.offsetHeight > 0 ? first : null;
    };
    const first = own();
    if (first) {
      first.scrollIntoView({ block: 'start' });
      return undefined;
    }
    const drawn = new MutationObserver(() => {
      const landing = own();
      if (!landing) return;
      landing.scrollIntoView({ block: 'start' });
      stop();
    });
    const late = setTimeout(() => {
      groups().find((each) => each.offsetHeight > 0)?.scrollIntoView({ block: 'start' });
      stop();
    }, LANDING_WAIT_MS);
    const stop = () => {
      drawn.disconnect();
      clearTimeout(late);
      for (const type of ['wheel', 'touchstart', 'keydown']) window.removeEventListener(type, stop);
    };
    drawn.observe(document.body, { childList: true, subtree: true });
    for (const type of ['wheel', 'touchstart', 'keydown']) window.addEventListener(type, stop, { passive: true });
    return stop;
  }, [product]);
}

export function SettingsPage({ inShell = false }) {
  const { user } = useAuth();
  const seat = useSettingsSeat();
  const openSignInDoor = useSignInDoor();
  useProductLanding();

  return (
    <AccountChrome width={540} bare={inShell}>
      <SettingsToasts>
        {/* An account's settings, or with none known on this browser the seat menu's word for the page. */}
        <h1 style={title}>{user ? t('shell.settings.title') : t('shell.account.settings')}</h1>

        {seat === 'loading' ? null : seat === 'signed-in' ? (
          <>
            <ProfileSection />
            <PlanSection />
            <AllowanceSection />
            <ProductSections zone="main" />
            <ConnectedToolsSection />
            <ApiKeysSection />
            <SessionsSection />
            <FeedbackSection />
            <ProductSections zone="data" />
            <CloseAccountSection />
          </>
        ) : (
          <>
            <div style={{ marginTop: 14 }}>
              <p style={signInLine}>{t('shell.settings.signedOut')}</p>
              <Button variant="primary" size="sm" onClick={openSignInDoor}>{t('shell.auth.signIn')}</Button>
            </div>
            {seat === 'browsers-own' && <>
              <ProductSections zone="main" signedOut />
              <ProductSections zone="data" signedOut />
            </>}
          </>
        )}
      </SettingsToasts>
    </AccountChrome>
  );
}

export default SettingsPage;

const title = { fontFamily: 'var(--font-text)', fontSize: '19px', fontWeight: 700, lineHeight: 1.25, margin: '4px 0 2px' };
const signInLine = { fontSize: 'var(--text-xs)', lineHeight: 1.5, color: 'var(--text-secondary)', margin: '0 0 10px' };
