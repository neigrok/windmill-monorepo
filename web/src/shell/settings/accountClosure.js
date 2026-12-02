// What closing an account does, in the words the close asks with: on the server, where signing in within 30 days brings the
// account back but not the tools and keys connected to it, and on this person's devices, then the exports to take first. Product names arrive from the registry, so the deal names every product the account holds and
// every export that exists.

import { joinLabels } from '../products.js';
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
