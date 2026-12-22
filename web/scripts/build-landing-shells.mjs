// Writes one shell per landing into the built app (dist, or the folder named): the page's first HTML, drawn by the landing
// itself, under the head and structured data landingHeads.js and the product's page give it.
import { readFileSync, writeFileSync, mkdirSync, readdirSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { basename, dirname, extname, join, resolve } from 'node:path';
import { createServer } from 'vite';
import { LANDING_HEADS, PRODUCT_LANDING_MODULE, SITE_ORIGIN, SITE_SCHEMA } from '../src/shell/marketing/landingHeads.js';
import { PRODUCTS } from '../src/shell/products.js';
import { APP_LOCALE } from '../src/platform/i18n/index.js';
import { catalogImports } from './catalogs.js';
import { checkBuiltShell } from './offlineShell.js';

// Catalog text is escaped for where it lands; an & that cannot open a character reference stays itself.
const htmlText = (value) => String(value).replace(/&(?=[#A-Za-z0-9])/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
const htmlAttribute = (value) => htmlText(value).replace(/"/g, '&quot;');

const web = fileURLToPath(new URL('../', import.meta.url));
const dist = resolve(process.argv[2] ?? join(web, 'dist'));
const built = readFileSync(join(dist, 'index.html'), 'utf8');

const root = LANDING_HEADS.find((head) => head.path === '/');
if (!root) throw new Error('build-landing-shells: landingHeads.js declares no "/" entry — the brand-root shell is what dist/index.html holds and every swap reads from it');

function swapOnce(text, from, to, where) {
  const first = text.indexOf(from);
  if (first === -1) throw new Error(`build-landing-shells: ${where} no longer holds the brand-root string landingHeads.js declares:\n  ${from}\nweb/index.html and src/shell/marketing/landingHeads.js are edited together.`);
  if (text.indexOf(from, first + 1) !== -1) throw new Error(`build-landing-shells: ${where} holds that string twice, so a swap would change one and leave the other:\n  ${from}`);
  return text.slice(0, first) + to + text.slice(first + from.length);
}

// description, og:description and twitter:description are byte-identical: scope each swap to one tag.
function swapInTag(html, marker, from, to) {
  const tags = html.match(new RegExp(`<[a-z]+[^>]*${marker}[^>]*>`, 'g'));
  if (!tags) throw new Error(`build-landing-shells: dist/index.html has no <… ${marker} …> tag to swap`);
  if (tags.length > 1) throw new Error(`build-landing-shells: dist/index.html carries ${tags.length} <… ${marker} …> tags — swapping the first and leaving the rest would ship two answers to one crawler`);
  return swapOnce(html, tags[0], swapOnce(tags[0], from, to, `the ${marker} tag`), `dist/index.html at ${marker}`);
}

// The questions as search reads them: the list the page draws, entry for entry.
function questionsSchema(page, url) {
  return {
    '@type': 'FAQPage',
    '@id': `${url}#questions`,
    'url': url,
    'mainEntity': page.questions.map((entry) => ({
      '@type': 'Question',
      'name': entry.question,
      'acceptedAnswer': { '@type': 'Answer', 'text': entry.answer },
    })),
  };
}

function renderSchema(head, page = null) {
  if (!head.schema) throw new Error(`build-landing-shells: the ${head.path} row declares no schema — a shell that reuses the brand root's would assert the wrong url from this one`);
  const url = `${SITE_ORIGIN}${head.path}`;
  const webPage = {
    '@type': 'WebPage',
    '@id': `${url}#webpage`,
    'url': url,
    'name': head.title,
    'description': head.description,
    'isPartOf': { '@id': `${SITE_ORIGIN}/#website` },
    'inLanguage': APP_LOCALE,
  };
  const graph = { '@context': 'https://schema.org', '@graph': [...SITE_SCHEMA, webPage, ...head.schema, ...(page ? [questionsSchema(page, url)] : [])] };
  const json = JSON.stringify(graph, null, 2).replace(/</g, '\\u003c').split('\n').map((line) => `      ${line}`).join('\n');
  return `<script type="application/ld+json">\n${json}\n    </script>`;
}

// The roadmap service (services/roadmap) rewrites everything between these when it serves a share page (/t/:id).
const UNFURL_SENTINELS = ['<!-- meta:unfurl:start -->', '<!-- meta:unfurl:end -->'];

const manifest = JSON.parse(readFileSync(join(dist, '.vite', 'manifest.json'), 'utf8'));

// A module's chunk in the manifest. Rollup gives a product's page chunk no facade, so the manifest keys it by its file:
// it is the dynamic entry named after the page that lazily loads its own folder's pictures.
function chunkOf(module) {
  const name = basename(module, extname(module));
  return manifest[module] ?? Object.values(manifest).find((entry) => entry.isDynamicEntry && entry.name === name
    && entry.dynamicImports?.some((imported) => dirname(imported) === dirname(module)));
}

// The shell's product landing and the product's page, each with its stylesheets.
function preloadTags(head) {
  const tags = [PRODUCT_LANDING_MODULE, head.module].flatMap((module) => {
    const entry = chunkOf(module);
    if (!entry) throw new Error(`build-landing-shells: ${head.path} needs the module ${module}, which is not in the Vite manifest — rename it where it is named or the shell preloads nothing`);
    return [`<link rel="modulepreload" crossorigin href="/${entry.file}">`, ...(entry.css ?? []).map((css) => `<link rel="stylesheet" crossorigin href="/${css}">`)];
  });
  return `${tags.join('\n    ')}\n  </head>`;
}

const rootSchema = renderSchema(root);

// The production React draws without the warnings a layout effect earns outside a browser.
process.env.NODE_ENV = 'production';
const renderer = await createServer({ configFile: false, root: web, appType: 'custom', logLevel: 'error',
  plugins: [catalogImports()], esbuild: { jsx: 'automatic' }, optimizeDeps: { noDiscovery: true }, server: { middlewareMode: true, hmr: false, watch: null } });
const { landingFirstHtml } = await renderer.ssrLoadModule('/src/shell/marketing/firstHtml.jsx');
const EMPTY_ROOT = '<div id="root"></div>';
const withFirstHtml = async (html, path) => swapOnce(html, EMPTY_ROOT, `<div id="root">${await landingFirstHtml(path)}</div>`, 'dist/index.html at the app root');

writeFileSync(join(dist, 'index.html'), await withFirstHtml(built, root.path));
checkBuiltShell(dist);

const shells = [];
for (const product of PRODUCTS) {
  const head = product.landing.head;
  const page = await product.landing.page();
  const canonical = `${SITE_ORIGIN}${head.path}`;
  let html = swapOnce(built, `<title>${htmlText(root.title)}</title>`, `<title>${htmlText(head.title)}</title>`, 'dist/index.html');
  html = swapInTag(html, 'name="description"', htmlAttribute(root.description), htmlAttribute(head.description));
  html = swapInTag(html, 'rel="canonical"', htmlAttribute(`${SITE_ORIGIN}/`), htmlAttribute(canonical));
  html = swapInTag(html, 'property="og:url"', htmlAttribute(`${SITE_ORIGIN}/`), htmlAttribute(canonical));
  html = swapInTag(html, 'property="og:title"', htmlAttribute(root.ogTitle), htmlAttribute(head.ogTitle));
  html = swapInTag(html, 'property="og:description"', htmlAttribute(root.ogDescription), htmlAttribute(head.ogDescription));
  html = swapInTag(html, 'property="og:image:alt"', htmlAttribute(root.imageAlt), htmlAttribute(head.imageAlt));
  html = swapInTag(html, 'name="twitter:title"', htmlAttribute(root.twitterTitle), htmlAttribute(head.twitterTitle));
  html = swapInTag(html, 'name="twitter:description"', htmlAttribute(root.twitterDescription), htmlAttribute(head.twitterDescription));
  html = swapInTag(html, 'name="twitter:image:alt"', htmlAttribute(root.imageAlt), htmlAttribute(head.imageAlt));
  html = swapOnce(html, rootSchema, renderSchema(head, page), 'dist/index.html at the JSON-LD block');
  html = await withFirstHtml(html, head.path);
  html = swapOnce(html, '</head>', preloadTags(head), 'dist/index.html at </head>');

  for (const sentinel of UNFURL_SENTINELS) {
    const at = html.indexOf(sentinel);
    if (at === -1 || html.indexOf(sentinel, at + 1) !== -1) throw new Error(`build-landing-shells: the ${head.path} shell does not carry exactly one ${sentinel} — the backend's share-page rewriter keys on it`);
  }

  mkdirSync(join(dist, head.path), { recursive: true });
  writeFileSync(join(dist, head.path, 'index.html'), html);
  shells.push(`${head.path}/index.html`);
}
await renderer.close();

console.log(`build-landing-shells: /index.html given its first HTML and ${shells.length} shells written, each with its own head, questions and first HTML — ${shells.join(', ')}`);

const sitemap = new Set(LANDING_HEADS.map((head) => `${SITE_ORIGIN}${head.path}`));
for (const file of readdirSync(dist).filter((name) => name.endsWith('.html'))) {
  const html = readFileSync(join(dist, file), 'utf8');
  if (/<meta name="robots" content="[^"]*noindex/.test(html)) continue;
  const canonical = /<link rel="canonical" href="([^"]+)"/.exec(html)?.[1];
  if (!canonical) throw new Error(`build-landing-shells: dist/${file} is indexable but names no canonical — it cannot be placed in the sitemap`);
  sitemap.add(canonical);
}
const urls = [...sitemap].sort();
writeFileSync(join(dist, 'sitemap.xml'), [
  '<?xml version="1.0" encoding="UTF-8"?>',
  '<!-- Generated by scripts/build-landing-shells.mjs from each page\'s own canonical. Do not hand-edit. -->',
  '<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">',
  ...urls.map((url) => `  <url><loc>${url}</loc></url>`),
  '</urlset>',
  '',
].join('\n'));

console.log(`build-landing-shells: sitemap.xml written with ${urls.length} urls — ${urls.join(', ')}`);
