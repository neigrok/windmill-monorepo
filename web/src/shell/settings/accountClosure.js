// What closing an account does, in the words the close asks with: what a store goes on charging, then the deal on the
// server, where signing in within 30 days brings the account back but not the tools and keys connected to it, and on this
// person's devices, then the exports to take first. Product names arrive from the registry, so the deal names every
// product the account holds and every export that exists.

import { joinLabels } from '../products.js';
import { formatMoney, shortDayMonth, storeDisplayName } from './format.js';
import { t } from '../i18n/settings/index.js';

export function closingDeal(productLabels, exportLabels) {
  return {
    server: [
      t('shell.closeAccount.dealSignsOut'),
      t('shell.closeAccount.dealWholeAccount', { products: joinLabels(productLabels) }),
      t('shell.closeAccount.dealGrace'),
    ],
    devices: [
      t('shell.closeAccount.dealDeviceData'),
      t('shell.closeAccount.dealOtherDevices'),
    ],
    exportFirst: exportLabels.length > 0
      ? t('shell.closeAccount.exportFirst', { count: exportLabels.length, products: joinLabels(exportLabels) })
      : null,
  };
}

export function storeChargeLine({ kind, stores, charge, date }) {
  const [store, second] = stores.map(storeDisplayName);
  const day = shortDayMonth(date);
  if (kind === 'renewing') {
    const amount = charge ? formatMoney(charge.amount, charge.currency) : '';
    if (amount && day) return t('shell.closeAccount.renewing', { store, amount, date: day });
    return t('shell.closeAccount.renewingNoCharge', { store });
  }
  if (kind === 'retrying') {
    if (day) return t('shell.closeAccount.retryingOn', { store, date: day });
    return t('shell.closeAccount.retrying', { store });
  }
  if (kind === 'renewalOff') return t('shell.closeAccount.renewalOff', { store });
  if (kind === 'twice') return t('shell.closeAccount.twice', { first: store, second });
  if (kind === 'unknown') return t('shell.closeAccount.unknown', { store });
  return null;
}
