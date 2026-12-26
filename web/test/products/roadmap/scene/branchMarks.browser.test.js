import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { once } from 'node:events';
import { fileURLToPath } from 'node:url';
import { chromium, webkit } from 'playwright';
import { createServer } from 'vite';
import { drawnFill, withBrowserErrors } from '../browserFixture.js';
import { catalogImports } from '../../../../scripts/catalogs.js';

const root = fileURLToPath(new URL('../../../../', import.meta.url));
// Two linked steps and a third apart, under a camera that stands still, the second one selected and so is its branch: what
// the Graph lays over its canvas to edit branches, wired as the scene wires it, without the canvas's own drawing, which
// needs WebGL2. The links a drag makes are the page's `links`.
const entry = `
import '/src/styles/global.css';
import '/src/products/roadmap/skilltree.css';
import { AffordanceLayer } from '/src/products/roadmap/scene/AffordanceLayer.js';
import { EdgeChrome } from '/src/products/roadmap/scene/EdgeChrome.js';
const canvas = document.querySelector('canvas');
const camera = { x: 0, y: 0, zoom: 1, viewportWidth: 600, viewportHeight: 400 };
const branch = { from: 'parts', to: 'rig' };
const model = { nodes: [{ id: 'parts', x: -150, y: 0 }, { id: 'rig', x: 150, y: 0 }, { id: 'wind', x: 0, y: 130 }], edges: [branch] };
window.links = [];
const affordances = new AffordanceLayer(canvas, {
  camera,
  pick: (x, y) => model.nodes.find((node) => Math.hypot(node.x + 300 - x, node.y + 200 - y) < 28)?.id ?? null,
  loopsOf: (id) => ({ requires: [], opens: id === 'rig' ? ['parts'] : [] }),
  onConnect: (...link) => window.links.push(['made', ...link]),
  onReconnect: (...link) => window.links.push(['moved', ...link]),
});
affordances.setModel(model);
affordances.setSelected('rig');
affordances.update(camera);
const edgeChrome = new EdgeChrome(canvas, { onReconnectStart: (edge, end, event) => affordances.connectGesture.startReconnect(edge, end, event) });
edgeChrome.setModel(model);
edgeChrome.setSelectedEdge(branch);
edgeChrome.update(camera);
`;
let server, origin;
const ready = (async () => {
  server = await createServer({ configFile: false, root, cacheDir: `${root}/node_modules/.vite-branch-marks-test`,
    plugins: [catalogImports(), { name: 'branch-marks-test', enforce: 'pre',
      resolveId(id) {
        if (id === '/branch-marks-entry.js') return '\0branch-marks-entry';
      },
      load(id) {
        if (id === '\0branch-marks-entry') return entry;
      },
      configureServer(vite) {
        vite.middlewares.use('/branch-marks-test', (_request, response) => {
          response.setHeader('Content-Type', 'text/html');
          response.end('<!doctype html><body data-brand="roadmap"><div style="position: relative; width: 600px; height: 400px"><canvas width="600" height="400" tabindex="0"></canvas></div><p>Name the boat parts, then rig the boat.</p><script type="module" src="/branch-marks-entry.js"></script>');
        });
      },
    }], server: { host: '127.0.0.1', port: 0 } });
  const listening = once(server.httpServer, 'listening');
  server.httpServer.listen(0, '127.0.0.1');
  await listening;
  origin = `http://127.0.0.1:${server.httpServer.address().port}`;
})();
ready.catch(() => {});
after(() => server?.close());

for (const engine of [chromium, webkit]) {
  test(`${engine.name()}: the words that refuse a loop read at 4.5:1 or more, and the × that removes a branch at 3:1 or more under the pointer, in light and dark`, async (t) => {
    await ready;
    const browser = await engine.launch({ headless: true });
    t.after(() => browser.close());
    const page = await browser.newPage({ reducedMotion: 'reduce' });
    await withBrowserErrors(page, async () => {
      const drawn = async (theme) => {
        await page.goto(`${origin}/branch-marks-test`);
        await page.evaluate((theme) => { document.documentElement.dataset.theme = theme; }, theme);

        await page.locator('.st-affordances--on .st-port').first().hover();
        await page.mouse.down();
        await page.mouse.move(150, 200);
        const refusal = page.locator('.st-connect-tip--on');
        const refused = `${await refusal.textContent()}: ${await drawnFill(refusal)}`;
        await page.mouse.up();

        const remove = page.locator('.st-edgechrome--on .st-edge-x');
        await remove.hover();
        return { refused, removes: await drawnFill(remove) };
      };

      assert.deepEqual({ light: await drawn('light'), dark: await drawn('dark') }, {
        light: { refused: 'This would create a loop: rgb(138, 58, 38) 7.74', removes: 'rgb(168, 78, 53) 5.52' },
        dark: { refused: 'This would create a loop: rgb(228, 182, 168) 10.05', removes: 'rgb(191, 106, 80) 4.69' },
      });
    });
  });

  test(`${engine.name()}: a link pulled from a step and a branch's end moved to another leave nothing selected on the page, make their link, and take the focus off the canvas`, async (t) => {
    await ready;
    const browser = await engine.launch({ headless: true });
    t.after(() => browser.close());
    const page = await browser.newPage();
    await withBrowserErrors(page, async () => {
      const dragged = async (handle) => {
        await page.goto(`${origin}/branch-marks-test`);
        await page.locator('canvas').focus();
        await page.evaluate(() => getSelection().selectAllChildren(document.querySelector('p')));
        await page.locator(handle).last().hover();
        await page.mouse.down();
        await page.mouse.move(300, 330, { steps: 4 });
        const selected = await page.evaluate(() => getSelection().toString());
        await page.mouse.up();
        return page.evaluate((selected) => ({ selected, left: getSelection().toString(), links: window.links, focus: document.activeElement.tagName }), selected);
      };

      assert.deepEqual({ pulled: await dragged('.st-affordances--on .st-port'), moved: await dragged('.st-edgechrome--on .st-edge-handle') }, {
        pulled: { selected: '', left: '', links: [['made', 'rig', 'wind']], focus: 'BODY' },
        moved: { selected: '', left: '', links: [['moved', 'parts', 'rig', 'parts', 'wind']], focus: 'BODY' },
      });
    });
  });
}
