import { AVAILABLE_LOCALES, SOURCE_LOCALE } from '../src/platform/i18n/index.js';

// A tier awaits its catalogs at the top of its module, so every build of the app's source targets browsers that can.
export const BUILD_TARGET = ['es2022', 'chrome89', 'edge89', 'firefox89', 'safari15'];

// How the catalogs build. A tier awaits its copy in the app language before its first message, so each tier's copy in one
// language is one chunk: the brand root's, the app chrome and home's and the settings page's gather every owner's catalog
// of that moment, and a landing's and the rooms' stay their owner's.
const CATALOG = /\/src\/(?:products\/)?([a-z-]+)\/i18n\/(?:(entry|app|settings|landing)\/)?([A-Za-z-]+)\.json$/;
const SHARED_MOMENTS = ['entry', 'app', 'settings'];

// The language a module is a catalog of, when it is not the source language; null for any other module.
export function catalogLocale(id) {
  const locale = CATALOG.exec(id.replace(/\\/g, '/'))?.[3];
  return locale && locale !== SOURCE_LOCALE && AVAILABLE_LOCALES.includes(locale) ? locale : null;
}

export function catalogChunk(id) {
  const locale = catalogLocale(id);
  if (!locale) return null;
  const [, owner, moment = owner === 'design-system' ? 'entry' : null] = CATALOG.exec(id.replace(/\\/g, '/'));
  if (SHARED_MOMENTS.includes(moment)) return `i18n-${moment}-${locale}`;
  return moment ? `i18n-${owner}-${moment}-${locale}` : `i18n-${owner}-${locale}`;
}

// A tier names its catalogs as Node reads them, `import(`./${locale}.json`, { with: { type: 'json' } })`. In the build
// each becomes a lookup in a glob of that folder's other languages, so English stays in the chunk that imports it and a
// language with no catalog rejects; any other import in a tier's index stops the build.
const CATALOG_IMPORT = /import\(`((?:\.\.?\/)(?:[a-z]+\/)?)\$\{(\w+)\}\.json`, \{ with: \{ type: 'json' \} \}\)/g;

export function catalogImports() {
  return {
    name: 'windmill:catalog-imports',
    enforce: 'pre',
    transform(code, id) {
      if (!/\/src\/.*\/i18n\/(?:[a-z]+\/)?index\.js$/.test(id.replace(/\\/g, '/'))) return null;
      const built = code.replace(CATALOG_IMPORT, (_, folder, locale) => `(import.meta.glob(['${folder}*.json', '!${folder}${SOURCE_LOCALE}.json'])`
        + `[\`${folder}\${${locale}}.json\`] ?? (() => Promise.reject(new Error(\`no \${${locale}} catalog in ${folder}\`))))()`);
      if (/\bimport\(/.test(built)) this.error(`${id} imports a catalog other than as import(\`./\${locale}.json\`, { with: { type: 'json' } })`);
      return { code: built, map: null };
    },
  };
}
