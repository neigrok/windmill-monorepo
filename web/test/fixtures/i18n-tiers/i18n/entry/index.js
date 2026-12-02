import { createTranslator, loadTranslation } from '../../../../../src/platform/i18n/index.js';
import en from './en.json' with { type: 'json' };

export const translation = (locale) => Promise.all([
  import(`./${locale}.json`, { with: { type: 'json' } }),
]);
export const t = createTranslator(en, await loadTranslation(translation));
