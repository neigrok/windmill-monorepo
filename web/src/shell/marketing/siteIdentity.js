// Pure data with no browser globals, so scripts/build-landing-shells.mjs can read it in Node.

import { t } from '../i18n/entry/index.js';
import { APP_LOCALE } from '../../platform/i18n/index.js';

export const SITE_ORIGIN = 'https://windmill.works';

export const SHARE_CARD_ALT = t('shell.site.shareCardAlt');

export const SITE_SCHEMA = [
  {
    '@type': 'WebSite',
    '@id': `${SITE_ORIGIN}/#website`,
    'url': `${SITE_ORIGIN}/`,
    'name': 'Windmill',
    'description': t('shell.site.description'),
    'inLanguage': APP_LOCALE,
    'publisher': { '@id': `${SITE_ORIGIN}/#organization` },
  },
  {
    '@type': 'Organization',
    '@id': `${SITE_ORIGIN}/#organization`,
    'name': 'Windmill',
    'url': `${SITE_ORIGIN}/`,
    'logo': {
      '@type': 'ImageObject',
      '@id': `${SITE_ORIGIN}/#logo`,
      'url': `${SITE_ORIGIN}/brand-logo.svg`,
      'caption': 'Windmill',
    },
    'image': { '@id': `${SITE_ORIGIN}/#logo` },
  },
];
