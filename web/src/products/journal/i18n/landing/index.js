import { createTranslator, loadTranslation } from '../../../../platform/i18n/index.js';
import entryEn from '../entry/en.json' with { type: 'json' };
import en from './en.json' with { type: 'json' };

export const translation = (locale) => Promise.all([
  import(`../entry/${locale}.json`, { with: { type: 'json' } }),
  import(`./${locale}.json`, { with: { type: 'json' } }),
]);
export const t = createTranslator({ ...entryEn, ...en }, await loadTranslation(translation));
