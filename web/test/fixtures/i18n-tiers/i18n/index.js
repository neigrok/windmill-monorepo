import { createTranslator, loadTranslation } from '../../../../src/platform/i18n/index.js';
import entryEn from './entry/en.json' with { type: 'json' };
import landingEn from './landing/en.json' with { type: 'json' };
import en from './en.json' with { type: 'json' };

export const translation = (locale) => Promise.all([
  import(`./entry/${locale}.json`, { with: { type: 'json' } }),
  import(`./landing/${locale}.json`, { with: { type: 'json' } }),
  import(`./${locale}.json`, { with: { type: 'json' } }),
]);
export const t = createTranslator({ ...entryEn, ...landingEn, ...en }, await loadTranslation(translation));
