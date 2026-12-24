// The product registry — the one place the shell learns which products exist.

import { roadmapRoutes } from '../products/roadmap/routes.js';
import { journalRoutes } from '../products/journal/routes.js';
import { gymRoutes } from '../products/gym/routes.js';
import { t } from './i18n/entry/index.js';

// In rail order; a product holds itself shut through `shell.status: 'pre-open'` in its route table.
export const PRODUCTS = [roadmapRoutes, journalRoutes, gymRoutes];

// The AI use Settings reads the account's allowance under: the first a product declares (`aiUse`), since the AI service
// answers the account's allowance whatever use names the pass (AI service §6.3). With none, Settings draws no meter.
export const ALLOWANCE_USE = PRODUCTS.find((product) => product.aiUse)?.aiUse ?? null;

// A product by its own name, Roadmap; what its scopes reach is named in auth/scopes.js, roadmaps.
export function productName(id) {
  return PRODUCTS.find((product) => product.id === id).label;
}

export function joinLabels(labels) {
  if (labels.length <= 1) return labels[0] ?? '';
  if (labels.length === 2) return t('shell.list.pair', { first: labels[0], last: labels[1] });
  return t('shell.list.series', { first: labels[0], rest: joinLabels(labels.slice(1)) });
}

export function activeProduct(hash = typeof window === 'undefined' ? '' : window.location.hash) {
  return PRODUCTS.find((p) => hash.startsWith(p.switchHash)) ?? PRODUCTS[0];
}

export function homeHash(hash) {
  return activeProduct(hash).home();
}
