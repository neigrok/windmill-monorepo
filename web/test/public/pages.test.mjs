import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import { loadScreen } from '../products/gym/harness.mjs';
import { LABELS } from '../../scripts/staticEvents.js';

const PAGES = new URL('../../public/', import.meta.url);
const pages = fs.readdirSync(PAGES).filter((name) => name.endsWith('.html')).sort();
const read = (name) => fs.readFileSync(new URL(name, PAGES), 'utf8');
const text = (html) => html.replace(/<script[\s\S]*?<\/script>|<style[\s\S]*?<\/style>/g, '').replace(/<[^>]+>/g, ' ');

// What the owner ruled for every page a visitor can read: one price, on the pricing page; no payment company, no
// refund promise; and an AI that guides rather than does the work.
test('no page but pricing states a price', () => {
  const priced = pages.filter((name) => name !== 'pricing.html' && /\$\s?\d/.test(text(read(name)) + (/<meta name="description" content="([^"]*)"/.exec(read(name))?.[1] ?? '')));
  assert.deepEqual(priced, []);
});

test('no page names a payment company or promises a refund, and none says the AI does the work', () => {
  const refused = ['Paddle', 'seller of record', 'money-back', '30-day', 'Apple’s fee', "Apple's fee", 'works for you', 'does it for you', 'never use your AI allowance'];
  const said = pages.flatMap((name) => refused.filter((phrase) => read(name).toLowerCase().includes(phrase.toLowerCase())).map((phrase) => `${name}: ${phrase}`));
  assert.deepEqual(said, []);
});

// The support page is one address a person, and a store listing, can always reach: every page in the family look links
// it from its footer row, and the 404 lists it.
test('every family page links Support from its footer row, and the 404 lists it', () => {
  const family = pages.filter((name) => name !== 'pricing-preview.html' && !/<html\b[^>]*\sdata-look=/.test(read(name)));
  assert.deepEqual(family, ['404.html', 'changelog.html', 'connect.html', 'gallery.html', 'privacy.html', 'refunds.html', 'support.html', 'terms.html']);
  for (const name of family) {
    const unlabelled = read(name).replace(/ data-(?:to|product)="[^"]*"/g, '');
    assert.ok(unlabelled.includes('<a href="/refunds.html">Refunds</a><a href="/changelog.html">Changelog</a><a href="/support.html">Support</a></span>'), name);
  }
  assert.ok(read('404.html').includes('<a href="/refunds.html">Refunds</a> · <a href="/support.html">Support</a></li>'));
});

// A page in the instrument look writes the site's footer by hand; it is the one the front page and the landings draw
// (SiteChrome.jsx), column by column and link by link, each link telling what the shared one tells, so the two cannot drift.
test('every instrument page\'s footer has the shared footer\'s columns, links and event labels, in its order', async () => {
  const { SITEMAP } = await loadScreen('shell/marketing/SiteChrome.jsx');
  const instrument = pages.filter((name) => /<html\b[^>]*\sdata-look="instrument"/.test(read(name)));
  assert.deepEqual(instrument, ['pricing.html']);
  const shared = SITEMAP.map(({ title, links }) => ({
    title,
    links: links.map(({ href, label, to, product }) => ({ href, label, to, ...(product ? { product } : {}) })),
  }));
  for (const name of instrument) {
    const html = read(name);
    const footer = html.slice(html.indexOf('<footer'), html.indexOf('</footer>'));
    assert.ok(footer.includes('<nav class="site-sitemap-columns" aria-label="Site" data-area="sitemap">'), name);
    const columns = [...footer.matchAll(/<h2 class="site-sitemap-title">([^<]*)<\/h2>\s*<ul>([\s\S]*?)<\/ul>/g)].map(([, title, list]) => ({
      title,
      links: [...list.matchAll(/<a href="([^"]+)" data-to="([^"]+)"(?: data-product="([^"]+)")?>([^<]*)<\/a>/g)]
        .map(([, href, to, product, label]) => ({ href, label, to, ...(product ? { product } : {}) })),
    }));
    assert.deepEqual(columns, shared, name);
  }
});

// The guide holds no script, so its commands, configurations and install links are written by hand: they are the ones the
// connect page gives out.
test('the connect guide gives the server\'s address, install links, commands and configuration as the connect page does', async () => {
  const { MCP_URL } = await loadScreen('shell/connect/mcpServer.js');
  const { CLIENTS } = await loadScreen('shell/connect/clients.js');
  const guide = read('connect.html');
  const blocks = [...guide.matchAll(/<pre class="pre">([\s\S]*?)<\/pre>/g)].map(([, block]) => block.replace(/<[^>]+>/g, ''));
  const client = (id) => CLIENTS.find((each) => each.id === id);
  const lastCode = (id) => client(id).blocks.filter((block) => block.kind === 'code').at(-1).text;
  const configs = blocks.filter((block) => /^\{/.test(block)).map((block) => JSON.parse(block));
  assert.deepEqual(configs, ['other', 'cursor', 'vscode'].map((id) => JSON.parse(lastCode(id))));
  assert.deepEqual(blocks.filter((block) => !/^\{|^#/.test(block)), [MCP_URL, client('claude-code').action.text, client('codex').action.text, lastCode('codex')]);
  const readme = blocks.find((block) => block.startsWith('#'));
  assert.deepEqual(JSON.parse(readme.slice(readme.indexOf('{'), readme.lastIndexOf('}') + 1)), JSON.parse(lastCode('other')));
  assert.deepEqual([...guide.matchAll(/href="((?:cursor|vscode):[^"]+)"/g)].map(([, href]) => href.replaceAll('&amp;', '&')),
    ['cursor', 'vscode'].map((id) => client(id).action.href));
});

// /events.js tells a link by the labels it carries and the area around it, read in document order; the skip link alone
// tells nothing.
test('every link on the support page but the skip link carries the labels of the one event it tells', () => {
  const html = read('support.html');
  assert.ok(html.includes('<html lang="en" data-page="support">'));
  let area = null;
  const links = [...html.slice(html.indexOf('<body')).matchAll(/<(\w+)\b[^>]*>/g)].flatMap(([tag, name]) => {
    const attribute = (key) => new RegExp(`\\s${key}="([^"]+)"`).exec(tag)?.[1] ?? null;
    area = attribute('data-area') ?? area;
    if (name !== 'a') return [];
    return [[attribute('href'), attribute('data-to') && area, attribute('data-to'), attribute('data-product')]];
  });
  const landing = (where) => ['roadmap', 'journal', 'gym'].map((product) => [`/${product}`, where, 'landing', product]);
  assert.deepEqual(links, [
    ['#content', null, null, null],
    ['/', 'header', 'home', null], ...landing('header'), ['/pricing.html', 'header', 'pricing', null],
    ['/?signin', 'header', 'sign_in', null], ['/#/app', 'header', 'app', null], ['/app/settings', 'header', 'settings', null], ['/#/app', 'header', 'app', null],
    ['mailto:hello@windmill.works', 'content', 'feedback', null], ['/', 'content', 'home', null],
    ['/app/settings', 'content', 'settings', null], ['/app/settings', 'content', 'settings', null],
    ['/privacy.html', 'content', 'privacy', null], ['/terms.html', 'content', 'terms', null], ['/pricing.html', 'content', 'pricing', null],
    ['/pricing.html', 'footer', 'pricing', null], ['/privacy.html', 'footer', 'privacy', null], ['/terms.html', 'footer', 'terms', null],
    ['/refunds.html', 'footer', 'refunds', null], ['/changelog.html', 'footer', 'changelog', null], ['/support.html', 'footer', 'support', null],
    ...landing('footer'), ['/gallery', 'footer', 'gallery', null], ['/connect.html', 'footer', 'connect', null],
  ]);
  for (const [, where, to, product] of links.slice(1)) {
    assert.ok(LABELS.area.includes(where) && LABELS.to.includes(to) && (product === null || LABELS.product.includes(product)), `${where} ${to} ${product}`);
  }
});
