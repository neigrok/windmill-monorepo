// The OAuth `scope` string is space-delimited `<product>:<level>`. An empty scope is the account-wide grant; a scope this
// build cannot read confers nothing. `products` below are those whose MCP server the scope is used at: it opens nothing of
// any other.

import { t } from '../i18n/settings/index.js';
import { FORMAT_LOCALE } from '../../platform/i18n/index.js';

const PRODUCTS = {
  roadmap: t('shell.scopes.roadmap'),
  gym: t('shell.scopes.gym'),
};

// A line is one whole sentence per product, so a language agrees its words with the product's noun.
const LEVELS = {
  read: { word: t('shell.scopes.read'), line: (product, label) => t('shell.scopes.readLine', { product, label }) },
  write: { word: t('shell.scopes.write'), line: (product, label) => t('shell.scopes.writeLine', { product, label }) },
  delete: { word: t('shell.scopes.delete'), line: (product, label) => t('shell.scopes.deleteLine', { product, label }) },
};
const LEVEL_LIST = new Intl.ListFormat(FORMAT_LOCALE, { type: 'unit', style: 'short' });

const LEVEL_ORDER = ['read', 'write', 'delete'];

// Said of a scope that opens nothing, to a person asked to allow it and in Settings' list.
export const REACHES_NOTHING = t('shell.scopes.nothing');

function productLabel(product) {
  return PRODUCTS[product] ?? product;
}

// accountWide is the '' grant only: an unreadable scope answers accountWide:false with no products.
export function readScope(scope) {
  const tokens = String(scope ?? '').trim().split(/\s+/).filter(Boolean);
  if (tokens.length === 0) return { accountWide: true, products: [] };

  const byProduct = new Map();
  for (const token of tokens) {
    const colon = token.lastIndexOf(':');
    if (colon <= 0 || colon === token.length - 1) continue;
    const product = token.slice(0, colon);
    const level = token.slice(colon + 1);
    if (!LEVELS[level]) continue;
    if (!byProduct.has(product)) byProduct.set(product, new Set());
    byProduct.get(product).add(level);
  }

  return {
    accountWide: false,
    products: [...byProduct].map(([product, levels]) => ({
      product,
      label: productLabel(product),
      levels: LEVEL_ORDER.filter((level) => levels.has(level)),
    })),
  };
}

// What allowing `scope` would open, for the consent card: a group per product with a line per level, none where it opens
// nothing.
export function consentSummary(scope, products) {
  const opened = levelsOpened(scope, products);
  return {
    groups: opened.map(({ product, label, levels }) => ({
      product,
      label,
      lines: levels.map((level) => ({ level, label: LEVELS[level].line(product, label) })),
    })),
    canDelete: opened.some(({ levels }) => levels.includes('delete')),
  };
}

// What a connected tool may do, in one line, for Settings' list.
export function summarizeScope(scope, products) {
  const opened = levelsOpened(scope, products);
  if (opened.length === 0) return REACHES_NOTHING;
  return opened.map((group) => t('shell.scopes.summary', { product: group.label, levels: LEVEL_LIST.format(group.levels.map((level) => LEVELS[level].word)) })).join(' · ');
}

// The levels a scope opens at the servers of `products`: an account-wide scope is every level there, and a level it holds
// for any other product opens nothing.
function levelsOpened(scope, products) {
  const { accountWide, products: listed } = readScope(scope);
  if (accountWide) return products.map((product) => ({ product, label: productLabel(product), levels: LEVEL_ORDER }));
  return listed.filter(({ product }) => products.includes(product));
}
