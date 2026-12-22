import { readFileSync, statSync } from 'node:fs';
import { join } from 'node:path';
import { AVAILABLE_LOCALES } from '../src/platform/i18n/index.js';
import { catalogLocale } from './catalogs.js';

export const PRECACHE_BUDGET = 4 * 1024 * 1024;

// offline-assets.json: `shell`, every file the shell and its rooms need in any language, and `locales`, the catalog
// chunks of each language by locale in the app's order (the source language's are in the shell). The worker stages the
// shell with the one language its browser reads, so the budget holds the shell with its largest language.
function budgetCheck(manifest, sizeOf) {
  const bytes = (files) => files.reduce((total, url) => total + sizeOf(url.slice(1)), 0);
  const shell = sizeOf('index.html') + bytes(manifest.shell);
  const largest = Math.max(...Object.values(manifest.locales).map(bytes));
  if (shell + largest > PRECACHE_BUDGET) throw new Error(`offline-shell: precache ${shell + largest} bytes exceeds ${PRECACHE_BUDGET}-byte budget`);
  return { shell, largest };
}

export function offlineShell() {
  return {
    name: 'windmill-offline-shell',
    enforce: 'post',
    generateBundle(_options, bundle) {
      const shell = new Set();
      const locales = Object.fromEntries(AVAILABLE_LOCALES.map((locale) => [locale, new Set()]));
      const visited = new Set();
      const visit = (name) => {
        if (visited.has(name)) return;
        visited.add(name);
        const item = bundle[name];
        if (!item) throw new Error(`offline-shell: missing bundled dependency ${name}`);
        if (item.type !== 'chunk') {
          shell.add(name);
          return;
        }
        // The showcase is a developer surface, and search by meaning's model runtime loads on its first use, never with the shell.
        if (Object.keys(item.modules).some((path) => /\/src\/showcase\/|\/node_modules\/(?:@huggingface\/transformers|onnxruntime-[a-z]+)\//.test(path))) return;
        const languages = new Set(Object.keys(item.modules).map(catalogLocale));
        const [language] = languages;
        if (languages.size === 1 && language) locales[language].add(name);
        else shell.add(name);
        for (const dependency of [...item.imports, ...item.dynamicImports,
          ...item.viteMetadata.importedCss, ...item.viteMetadata.importedAssets]) visit(dependency);
      };
      for (const [name, item] of Object.entries(bundle)) if (item.type === 'chunk' && item.isEntry) visit(name);
      const urls = (names) => [...names].sort().map((name) => `/${name}`);
      const manifest = { shell: urls(shell), locales: Object.fromEntries(Object.entries(locales).map(([locale, names]) => [locale, urls(names)])) };
      budgetCheck(manifest, (name) => Buffer.byteLength(name === 'index.html' ? bundle['index.html']?.source ?? '' : bundle[name].code ?? bundle[name].source));
      this.emitFile({ type: 'asset', fileName: 'offline-assets.json', source: JSON.stringify(manifest) });
    },
  };
}

// The built files as the worker will stage them, measured once index.html holds its first HTML.
export function checkBuiltShell(dist) {
  const manifest = JSON.parse(readFileSync(join(dist, 'offline-assets.json'), 'utf8'));
  const { shell, largest } = budgetCheck(manifest, (name) => statSync(join(dist, name)).size);
  console.log(`Offline shell: ${manifest.shell.length} assets, ${shell} bytes, with its largest language ${shell + largest}/${PRECACHE_BUDGET} bytes`);
}
