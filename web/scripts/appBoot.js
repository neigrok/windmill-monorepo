import fs from 'node:fs';
import { AVAILABLE_LOCALES, SOURCE_LOCALE } from '../src/platform/i18n/index.js';
import { catalogLocale } from './catalogs.js';

// Paints a page's ground before the bundle arrives: an app room's own, or the family's on the brand
// root and the product landings. Every other path is left alone — /t/:id share pages included.
const GROUND = '--neutral-50';
const THEMES = ['light', 'dark'];
// 'clay' is the neutral rooms' brand.
const brandsOf = (products) => ['clay', ...new Set(products.map((product) => product.shell.scope.brand))];

// The custom properties a token sheet declares under exactly `selector`, a later block's over an earlier one's.
export function declarations(css, selector) {
  const found = {};
  const pattern = new RegExp(`(^|,)\\s*${selector.replace(/[[\]"$^*+?.()|{}\\]/g, '\\$&')}\\s*(,[^{]*)?\\{([^}]*)\\}`, 'gm');
  for (const block of css.replace(/\/\*[\s\S]*?\*\//g, '').matchAll(pattern)) {
    for (const line of block[3].split(';')) {
      const colon = line.indexOf(':');
      const [name, value] = [line.slice(0, colon), line.slice(colon + 1)];
      if (colon > 0 && value.trim()) found[name.trim()] = value.trim();
    }
  }
  return found;
}

export function readGrounds(colorsCss, palettesCss, brands) {
  const root = declarations(colorsCss, ':root');
  const night = declarations(colorsCss, '[data-theme="dark"]');
  for (const [where, block] of [['root', root], ['the dark block', night]]) {
    if (block['--surface-canvas'] !== `var(${GROUND})`) {
      throw new Error(`appBoot: tokens/colors.css no longer says --surface-canvas: var(${GROUND}) at ${where}, so the boot ground can no longer be read off ${GROUND} — teach readGrounds the new shape rather than letting it emit a stale colour`);
    }
  }

  const grounds = {};
  for (const theme of THEMES) {
    for (const brand of brands) {
      const pair = declarations(palettesCss, `[data-theme="${theme}"][data-brand="${brand}"]`);
      const ground = pair[GROUND] ?? (theme === 'dark' ? night[GROUND] : root[GROUND]);
      if (!/^#[0-9A-Fa-f]{6}$/.test(ground)) {
        throw new Error(`appBoot: the ${theme} ${brand} ground read as "${ground}" rather than a hex — tokens/palettes.css changed shape and the boot would paint a colour nobody chose`);
      }
      grounds[`${theme}|${brand}`] = ground;
    }
  }
  return grounds;
}

function assetsFor(bundle, modules, alreadyNamed = []) {
  if (!bundle) return [];

  // Match by the module a chunk contains: a merged chunk records no facade.
  const owner = (module) => Object.values(bundle).find(
    (chunk) => chunk.modules && Object.keys(chunk.modules).some((id) => id.replace(/\\/g, '/').endsWith(module)),
  );

  const assets = [];
  const seen = new Set();
  const walk = (chunk) => {
    if (!chunk || seen.has(chunk.fileName)) return;
    seen.add(chunk.fileName);
    assets.push(`/${chunk.fileName}`);
    for (const css of chunk.viteMetadata?.importedCss ?? []) assets.push(`/${css}`);
    for (const name of chunk.imports ?? []) walk(bundle[name]);
  };

  for (const module of modules) {
    const chunk = owner(module);
    if (!chunk) throw new Error(`appBoot: no built chunk contains ${module} — the room would preload nothing, and a rename is the usual reason`);
    walk(chunk);
  }
  return assets.filter((asset) => !alreadyNamed.includes(asset));
}

// The catalogs a page awaits before its first message in `locale`, by page path (under '' those every page awaits: the
// entry's and those of the product sessions mounted over every route; under a path, its own beyond those), each named as
// its chunk is past `/assets/i18n-` and before `.js`.
const CATALOG_URL = /^\/assets\/i18n-([A-Za-z0-9_-]+)\.js$/;
function catalogsFor(bundle, everyPage, modulesByPath, locale) {
  if (!bundle) return {};
  const owner = (module) => {
    const chunk = Object.values(bundle).find((each) => each.modules && Object.keys(each.modules).some((id) => id.replace(/\\/g, '/').endsWith(module)));
    if (!chunk) throw new Error(`appBoot: no built chunk contains ${module} — the boot would preload none of its copy, and a rename is the usual reason`);
    return chunk;
  };
  const catalogs = (chunks) => {
    const found = new Set();
    const seen = new Set();
    const walk = (chunk) => {
      if (!chunk || seen.has(chunk.fileName)) return;
      seen.add(chunk.fileName);
      for (const name of chunk.dynamicImports ?? []) {
        const imported = bundle[name];
        if (!imported?.modules || !Object.keys(imported.modules).every((id) => catalogLocale(id) === locale)) continue;
        const named = CATALOG_URL.exec(`/${name}`);
        if (!named) throw new Error(`appBoot: the catalog chunk ${name} is not named /assets/i18n-<name>.js, so the boot could not preload it`);
        found.add(named[1]);
      }
      for (const name of chunk.imports ?? []) walk(bundle[name]);
    };
    chunks.forEach(walk);
    return [...found].sort();
  };
  const shared = catalogs([...Object.values(bundle).filter((chunk) => chunk.isEntry), ...everyPage.map(owner)]);
  const pages = Object.entries(modulesByPath).map(([path, modules]) => [path, catalogs(modules.map(owner)).filter((name) => !shared.includes(name))]);
  return Object.fromEntries([['', shared], ...pages].filter(([, names]) => names.length));
}

// The app's pages that are no room: its home and the settings page.
const APP_HOME = '/app';
const APP_SETTINGS = '/app/settings';

// `theme` null means the room follows the device.
function readRooms(products) {
  return products
    .filter((product) => product.shell.status === 'open')
    .map((product) => ({
      path: product.shell.room,
      brand: product.shell.scope.brand,
      theme: product.shell.scope.theme ?? null,
      modules: ['src/shell/chrome/Shell.jsx', product.shell.module],
    }));
}

// The brand root wears clay; an open product's landing wears that product, as its room does.
export function readLandings(products) {
  return [
    { path: '/', brand: 'clay' },
    ...products
      .filter((product) => product.shell.status === 'open')
      .map((product) => ({ path: product.shell.landingHref, brand: product.shell.scope.brand })),
  ];
}

// The ladder appearance.js states, in ES5: an explicit choice, else the device, else light. Shared with
// scripts/staticAppearance.js, so the static pages' toggle reads the same rungs the boot does.
export const resolveTheme = (storageKey) => `if(!t){var s=null;try{s=localStorage.getItem('${storageKey}')}catch(e){}
t=(s==='light'||s==='dark')?s:((window.matchMedia&&window.matchMedia('(prefers-color-scheme: dark)').matches)?'dark':'light')}`;

// Stamps <html> with what was decided (k = the kind of page, t = theme, b = brand) and tells the
// browser's own chrome the ground. A landing or a static page by day is stamped as booting and
// nothing more — the pixels of a landing by day are the pixels it had before any of this existed,
// and its root stamps nothing by day either. Each rewritten meta keeps what it replaced in `data-was`.
const STAMP = `d.setAttribute('data-wm-boot',k);if(k!=='app'&&t!=='dark')return;
d.setAttribute('data-theme',t);d.setAttribute('data-brand',b);
var g=G[t+'|'+b];if(g){d.style.setProperty('--wm-boot-ground',g);
var m=document.querySelector('meta[name="theme-color"]');if(m){m.setAttribute('data-was',m.content);m.setAttribute('content',g)}}
var c=document.querySelector('meta[name="color-scheme"]');if(c){c.setAttribute('data-was',c.content);c.setAttribute('content',t)}`;

// The app language, as src/platform/i18n/index.js resolves it from the browser's languages, in ES5: the first the app
// ships, matched by language alone (`in` is Indonesian), else the source language.
const resolveLanguage = `var A=${JSON.stringify(AVAILABLE_LOCALES)},q=(typeof navigator!=='undefined'&&navigator.languages)||[],x=A[0];
function lg(s){s=String(s).toLowerCase().replace(/_/g,'-').split('-')[0];return s==='in'?'id':s}
find:for(var y=0;y<q.length;y++){for(var z=0;z<A.length;z++){if(lg(A[z])===lg(q[y])){x=A[z];break find}}}`;

// `catalogs` holds, by locale other than the source, the catalog chunks each page path awaits (the entry's under ''), by
// the name between /assets/i18n- and .js.
// A visitor in another language preloads them with the page's code, and a landing's first HTML, written in the source
// language, stays hidden until the page draws in the visitor's language (BOOT_STYLE bounds the wait).
export function bootScript(rooms, landings, grounds, neutral, storageKey, catalogs = {}) {
  const table = rooms.map((room) => [room.path, room.brand, room.theme, room.assets]);
  const openPages = landings.map((landing) => [landing.path, landing.brand]);
  return `(function(){var d=document.documentElement,p=location.pathname,k=null,b='clay',t=null,a=[],w=null;
var R=${JSON.stringify(table)},L=${JSON.stringify(openPages)},G=${JSON.stringify(grounds)},C=${JSON.stringify(catalogs)};
if(p==='/app'||p.slice(0,5)==='/app/'){k='app';a=${JSON.stringify(neutral)};
w=p.slice(0,${APP_SETTINGS.length})==='${APP_SETTINGS}'?'${APP_SETTINGS}':'${APP_HOME}';
for(var i=0;i<R.length;i++){if(p===R[i][0]||p.slice(0,R[i][0].length+1)===R[i][0]+'/'){b=R[i][1];t=R[i][2];a=R[i][3];w=R[i][0];break}}}
else{for(var j=0;j<L.length;j++){if(p===L[j][0]||p===L[j][0]+'/'){k='landing';b=L[j][1];w=L[j][0];break}}}
if(!k)return;
${resolveTheme(storageKey)}
${resolveLanguage}
if(x!=='${SOURCE_LOCALE}'){var c=C[x]||{},e=(c['']||[]).concat(c[w]||[]);for(var f=0;f<e.length;f++)a=a.concat('/assets/i18n-'+e[f]+'.js');if(k==='landing'){d.setAttribute('data-wm-awaits-language',x);d.setAttribute('data-wm-awaits-until',String(Math.round((window.performance&&performance.now?performance.now():0)+${LANGUAGE_WAIT_MS})))}}
for(var n=0;n<a.length;n++){var l=document.createElement('link'),u=a[n];
if(u.slice(-4)==='.css'){l.rel='preload';l.as='style'}else{l.rel='modulepreload'}
l.crossOrigin='';l.href=u;document.head.appendChild(l)}
${STAMP}})();`;
}

// The plain HTML pages in public/ link this as /boot.js (scripts/staticPageAssets.js): every one of
// them is a neutral page, so it is clay in whichever theme the visitor chose.
export function staticBootScript(grounds, storageKey) {
  return `(function(){var d=document.documentElement,k='static',b='clay',t=null,G=${JSON.stringify(grounds)};
${resolveTheme(storageKey)}
${STAMP}})();`;
}

// The ground is a custom-property FALLBACK: an inline background would outlive the room. The no-JS
// fallback body is hidden in an app room only, where the script that mounts over it is coming; a
// landing shell or a static page keeps its body on screen, but for a visitor in another language a landing's
// stays hidden until the page draws in that language (SiteFrame lifts the mark), or for LANGUAGE_WAIT_MS at most.
// How long a landing's English first HTML waits unseen for the page in the visitor's language.
export const LANGUAGE_WAIT_MS = 2500;

export const BOOT_STYLE = `html[data-wm-boot]{background:var(--surface-canvas,var(--wm-boot-ground))}
html[data-wm-boot="app"] #root>main{display:none}
html[data-wm-awaits-language] #root{visibility:hidden;animation:wm-awaits-language 0s ${LANGUAGE_WAIT_MS / 1000}s forwards}
@keyframes wm-awaits-language{to{visibility:visible}}`;

export function appBoot() {
  return {
    name: 'windmill:app-boot',
    transformIndexHtml: {
      order: 'post',
      async handler(html, ctx) {
        const { PRODUCTS } = await import(new URL('../src/shell/products.js', import.meta.url).href);
        const { KEY } = await import(new URL('../src/shell/appearance.js', import.meta.url).href);
        const grounds = readGrounds(
          fs.readFileSync(new URL('../src/styles/tokens/colors.css', import.meta.url), 'utf8'),
          fs.readFileSync(new URL('../src/styles/tokens/palettes.css', import.meta.url), 'utf8'),
          brandsOf(PRODUCTS),
        );
        const alreadyNamed = [...html.matchAll(/"\/assets\/[^"]+"/g)].map((hit) => hit[0].slice(1, -1));
        const rooms = readRooms(PRODUCTS).map((room) => ({ ...room, assets: assetsFor(ctx.bundle, room.modules, alreadyNamed) }));
        const neutral = assetsFor(ctx.bundle, ['src/shell/chrome/Shell.jsx'], alreadyNamed);
        const landings = readLandings(PRODUCTS);
        const { PRODUCT_LANDING_MODULE } = await import(new URL('../src/shell/marketing/landingHeads.js', import.meta.url).href);
        const sessions = [...new Set(PRODUCTS.flatMap((product) => product.session?.modules ?? []))];
        const pages = {
          [APP_HOME]: ['src/shell/chrome/Shell.jsx'],
          [APP_SETTINGS]: ['src/shell/chrome/Shell.jsx', 'src/shell/settings/SettingsPage.jsx'],
          ...Object.fromEntries(rooms.map((room) => [room.path, room.modules])),
          ...Object.fromEntries(PRODUCTS.filter((product) => product.shell.status === 'open')
            .map((product) => [product.shell.landingHref, [PRODUCT_LANDING_MODULE, product.landing.head.module]])),
        };
        const catalogs = Object.fromEntries(AVAILABLE_LOCALES.filter((locale) => locale !== SOURCE_LOCALE)
          .map((locale) => [locale, catalogsFor(ctx.bundle, sessions, pages, locale)]).filter(([, paths]) => Object.keys(paths).length));

        return {
          html,
          tags: [
            // End of <head>: the script rewrites metas that do not exist at head-prepend.
            { tag: 'style', children: BOOT_STYLE, injectTo: 'head' },
            { tag: 'script', children: bootScript(rooms, landings, grounds, neutral, KEY, catalogs), injectTo: 'head' },
          ],
        };
      },
    },
  };
}
