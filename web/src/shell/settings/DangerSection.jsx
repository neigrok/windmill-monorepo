// Danger: closing the account, last on the page. The close asks in a dialog that says first what a store goes on charging,
// with the way to cancel there, then what happens on the server and on this person's devices, names the exports to take
// first, and arms only once the account's own email is typed, which catches the wrong-account case. The auth provider
// runs the close and reports what it did not expect; the dialog says whether signing in again or another try is what
// mends a close that did not finish.

import React, { useEffect, useId, useRef, useState } from 'react';
import { Input } from '../../design-system';
import { track } from '../../telemetry/beacon.js';
import { useAuth } from '../auth/AuthProvider.jsx';
import { useOptionalEntitlements } from '../billing/EntitlementsProvider.jsx';
import { closeAccountNotice, telemetryStore } from '../billing/subscription.js';
import { PRODUCTS } from '../products.js';
import { closingDeal, storeChargeLine } from './accountClosure.js';
import { ConfirmDialog } from './ConfirmDialog.jsx';
import { storeDisplayName } from './format.js';
import { ExternalLink, Group, Row, Section } from './Section.jsx';
import { t } from '../i18n/settings/index.js';

const DEAL = closingDeal(
  PRODUCTS.map((product) => product.label),
  PRODUCTS.filter((product) => product.settingsSections?.exports).map((product) => product.label),
);

export function DangerSection() {
  const [asking, setAsking] = useState(false);
  const open = () => {
    setAsking(true);
    track('settings_confirm', { act: 'close_account', step: 'opened' });
  };
  const cancel = () => {
    track('settings_confirm', { act: 'close_account', step: 'cancelled' });
    setAsking(false);
  };
  return (
    <Section id="danger" title={t('shell.settings.danger')} purpose={t('shell.settings.dangerPurpose')}>
      <Group>
        <Row label={t('shell.closeAccount.act')} description={t('shell.closeAccount.rowLine')}
          control={<button type="button" className="wm-settings-danger-button" onClick={open}>{t('shell.closeAccount.act')}</button>} />
      </Group>
      {asking && <CloseAccountDialog onCancel={cancel} />}
    </Section>
  );
}

export default DangerSection;

function CloseAccountDialog({ onCancel }) {
  const { user, closeAccount } = useAuth();
  const { subscription = null, subscriptionStatus = 'loading' } = useOptionalEntitlements() ?? {};
  const field = useId();
  const [typed, setTyped] = useState('');
  const [closing, setClosing] = useState(false);
  const [failure, setFailure] = useState(null);
  const shownStores = useRef(new Set());

  const notice = closeAccountNotice(subscriptionStatus, subscription);
  const chargeLine = storeChargeLine(notice);
  const chargingStores = notice.kind === 'unknown' ? [] : notice.links.map((link) => telemetryStore(link.store));
  useEffect(() => {
    for (const store of chargingStores) {
      if (shownStores.current.has(store)) continue;
      shownStores.current.add(store);
      track('account_close_store_link_shown', { store });
    }
  }, [chargingStores.join(',')]);

  const matches = typed.trim().toLowerCase() === user.email.toLowerCase();
  const close = async () => {
    if (!matches || closing) return;
    setClosing(true);
    setFailure(null);
    try {
      await closeAccount(user.id);
      track('account_close', { outcome: 'closed' });
      window.location.hash = '#/';
    } catch (error) {
      const lapsed = error?.status === 401;
      track('account_close', { outcome: lapsed ? 'lapsed' : 'failed' });
      setClosing(false);
      setFailure(lapsed ? t('shell.settings.lapsed') : t('shell.closeAccount.failed'));
    }
  };

  return (
    <ConfirmDialog wide title={t('shell.closeAccount.title')} act={t('shell.closeAccount.act')} busyAct={t('shell.closeAccount.closing')}
      busy={closing} armed={matches} failure={failure} onConfirm={close} onCancel={onCancel}>
      {chargeLine && <p>{chargeLine}</p>}
      {notice.links.map((link) => (
        <ExternalLink key={link.store} href={link.url} onClick={() => track('subscription_manage_opened', {
          store: telemetryStore(link.store), from: 'close_account', reason: 'manage',
        })}>
          {t('shell.closeAccount.cancelWith', { store: storeDisplayName(link.store) })}
        </ExternalLink>
      ))}
      <h3>{t('shell.closeAccount.onServer')}</h3>
      <ul>{DEAL.server.map((line) => <li key={line}>{line}</li>)}</ul>
      <h3>{t('shell.closeAccount.onDevices')}</h3>
      <ul>{DEAL.devices.map((line) => <li key={line}>{line}</li>)}</ul>
      {DEAL.exportFirst && <p>{DEAL.exportFirst}</p>}
      <label htmlFor={field}>
        {t('shell.closeAccount.confirmLabel', { email: user.email })}
        <Input id={field} type="email" value={typed} placeholder={user.email}
          onChange={(event) => { setTyped(event.target.value); if (failure) setFailure(null); }} />
      </label>
    </ConfirmDialog>
  );
}
