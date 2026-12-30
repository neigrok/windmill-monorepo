import assert from 'node:assert/strict';
import fs from 'node:fs';
import test from 'node:test';
import vm from 'node:vm';

const read = (path) => fs.readFileSync(new URL(`../../${path}`, import.meta.url), 'utf8');

// The page's own script, run beside a button, as the phone's browser runs it. Anything else it reached for is not there.
function open({ address, languages, userAgent }) {
  const [, script] = /<script>([\s\S]*?)<\/script>/.exec(read('public/signin/apple/index.html'));
  const button = { href: '/', textContent: 'Open Windmill' };
  const documentElement = { lang: 'en' };
  const { host, pathname, search } = new URL(address);
  vm.runInNewContext(script, {
    location: { host, pathname, search },
    navigator: { languages, userAgent },
    document: { documentElement, getElementById: (id) => (id === 'open' ? button : null) },
  });
  return { lang: documentElement.lang, ...button };
}

test('on a phone with Android the one button opens the app by its package, with the address as it came', () => {
  assert.deepEqual(open({
    address: 'https://windmill.works/signin/apple?code=John_Doe-43',
    languages: ['xx', 'de-AT', 'en'],
    userAgent: 'Mozilla/5.0 (Linux; Android 16; Pixel)',
  }), {
    lang: 'de',
    href: 'intent://windmill.works/signin/apple?code=John_Doe-43#Intent;scheme=https;package=works.windmill.app;end',
    textContent: 'Windmill öffnen',
  });
});

test('anywhere else the button leads to the site, since there is no such app to open', () => {
  assert.deepEqual(open({
    address: 'https://windmill.works/signin/apple?error=cancelled',
    languages: ['xx'],
    userAgent: 'Mozilla/5.0 (Macintosh)',
  }), { lang: 'en', href: '/', textContent: 'Open Windmill' });
});

test('the button says what the site\'s own button says, in each of its languages', () => {
  const catalogs = fs.readdirSync(new URL('../../src/shell/i18n/entry/', import.meta.url)).filter((name) => name.endsWith('.json'));
  const said = catalogs.map((name) => open({
    address: 'https://windmill.works/signin/apple',
    languages: [name.replace('.json', '')],
    userAgent: '',
  }).textContent);
  assert.deepEqual(said, catalogs.map((name) => JSON.parse(read(`src/shell/i18n/entry/${name}`))['shell.brandLanding.open']));
  assert.equal(open({ address: 'https://windmill.works/signin/apple', languages: ['in-ID'], userAgent: '' }).lang, 'id');
});

test('the page loads the site\'s sheets, its theme and its mark, and no script that tells or sends anything', () => {
  const page = read('public/signin/apple/index.html');
  assert.deepEqual([...page.matchAll(/ (?:src|href)="([^"]+)"/g)].map(([, address]) => address),
    ['/favicon.ico', '/favicon.svg', '/boot.js', '/fonts.css', '/chrome.css', '/brand-mark.svg', '/brand-mark-night.svg', '/']);
  assert.ok(page.includes('<meta name="robots" content="noindex" />'));
});

test('the site\'s file for links names the Android app, and holds its certificates once they are decided', () => {
  assert.deepEqual(JSON.parse(read('public/.well-known/assetlinks.json')), [{
    relation: ['delegate_permission/common.handle_all_urls'],
    target: { namespace: 'android_app', package_name: 'works.windmill.app', sha256_cert_fingerprints: [] },
  }]);
});
