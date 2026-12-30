// The shell in a browser, its rooms stand-ins and its account played: `?room=`, `?ghost` and `?dark` say which head is drawn.

import { after } from 'node:test';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { createServer } from 'vite';
import { SYNC_STATUS, SYNC_OFFLINE_SHORT, ANONYMOUS_OWNER, ANONYMOUS_OWNER_SHORT } from '../../../src/products/roadmap/copy.js';
import { beacon, withBrowserErrors } from '../../products/roadmap/browserFixture.js';
import { catalogImports } from '../../../scripts/catalogs.js';

export const offline = { line: SYNC_STATUS.offline, short: SYNC_OFFLINE_SHORT, icon: 'offline', narrow: 'icon' };
export const deviceLine = { line: ANONYMOUS_OWNER, short: ANONYMOUS_OWNER_SHORT };

const root = fileURLToPath(new URL('../../../', import.meta.url));
const entry = `
import React from 'react';
import { createRoot } from 'react-dom/client';
import { Shell } from '/src/shell/chrome/Shell.jsx';
import { registerRoomStatus } from '/src/shell/roomStatus.js';
import { registerRoomActions } from '/src/shell/roomActions.jsx';
import { PRODUCTS } from '/src/shell/products.js';
import { Activity, Download, GitFork, Keyboard, Plus, Share2, Sparkles } from 'lucide-react';
import { focusRoomAction } from '/src/shell/roomActions.jsx';
import '/src/styles/global.css';
window.publish = (status) => {
  window.statusLease ??= registerRoomStatus();
  window.statusLease.publish(status);
  return () => { window.statusLease.release(); window.statusLease = null; };
};
const icons = { Activity, Download, GitFork, Keyboard, Plus, Share2, Sparkles };
window.focusRoomAction = focusRoomAction;
window.chosen = [];
window.publishActions = (actions) => {
  window.actionsLease ??= registerRoomActions();
  window.actionsLease.publish(actions.map((action) => ({ ...action, icon: icons[action.icon],
    onSelect: (opener) => window.chosen.push([action.id, opener?.getAttribute('aria-label') ?? opener?.textContent ?? null]) })));
};
const outside = () => React.createElement('button', { id: 'outside' }, 'Outside');
const query = new URLSearchParams(location.search);
const room = query.get('room') ?? (query.has('shared') ? 'roadmap' : null);
const props = { location: { pathname: room ? '/app/' + room : '/app', hash: '', search: '' } };
if (room === 'roadmap') {
  props.location = { pathname: '/', hash: '#/demo', search: '' };
  props.roomProduct = PRODUCTS.find((product) => product.id === 'roadmap');
} else if (room === 'home') {
  props.location.pathname = '/app';
} else if (!room) {
  props.neutral = { Component: outside };
}
createRoot(document.getElementById('root')).render(React.createElement(Shell, props));
`;
let server, origin, ready;
const browsers = new Map();

// `name` is the test file's own: the files run side by side, each with its own cache of what Vite prepares.
export function startShellHost(name) {
  ready = (async () => {
    server = await createServer({ configFile: false, root, cacheDir: `${root}/node_modules/.vite-${name}-test`,
      plugins: [catalogImports(), { name: 'shell-status-test', enforce: 'pre',
        resolveId(id, importer) {
          if (id === '/shell-status-entry.js') return '\0shell-status-entry';
          if (id === './ShellHome.jsx' && importer?.endsWith('/shell/chrome/Shell.jsx')) return '\0shell-status-room';
          if (importer?.endsWith('/routes.js') && ['./index.js', './JournalApp.jsx', './GymApp.jsx', './CanvasGhost.jsx', './RoutinesGhost.jsx'].includes(id)) return '\0shell-status-room';
          if (id.endsWith('/auth/AuthProvider.jsx')) return '\0shell-status-auth';
          if (id.endsWith('/auth/SignInDoor.jsx')) return '\0shell-status-door';
          if (id.endsWith('/telemetry/beacon.js')) return '\0shell-status-events';
        },
        load(id) {
          if (id === '\0shell-status-entry') return entry;
          if (id === '\0shell-status-room') return `import React from 'react'; const Room = () => React.createElement('button', { id: 'outside' }, 'Outside'); export { Room as SkillTreeApp, Room as JournalApp, Room as GymApp, Room as ShellHome, Room as CanvasGhost, Room as RoutinesGhost };`;
          if (id === '\0shell-status-auth') return `export const useAuth = () => ({ status: location.search.includes('ghost') ? 'ghost' : 'signed-in', user: location.search.includes('ghost') ? null : { name: 'Ada' }, signOut() {} });`;
          if (id === '\0shell-status-door') return `export const useSignInDoor = () => () => { window.signInOpened = true; }; export const useSignInDoorHost = () => () => {};`;
          if (id === '\0shell-status-events') return beacon;
        },
        configureServer(vite) {
          vite.middlewares.use('/shell-status-test', (_request, response) => {
            response.setHeader('Content-Type', 'text/html');
            response.end('<!doctype html><meta name="viewport" content="width=device-width"><div id="root"></div><script type="module" src="/shell-status-entry.js"></script>');
          });
        },
      }], optimizeDeps: { include: ['react', 'react-dom/client', 'lucide-react'] },
      server: { host: '127.0.0.1', port: 0, fs: { allow: [fileURLToPath(new URL('../../../../', import.meta.url))] } },
    });
    await server.listen(0);
    origin = `http://127.0.0.1:${server.httpServer.address().port}`;
  })();
  ready.catch(() => {});
}

after(async () => {
  for (const browser of browsers.values()) await browser.then((instance) => instance.close(), () => {});
  await server?.close();
});

export async function visit(t, width, run, query = '', engine = chromium) {
  await ready;
  if (!browsers.has(engine)) browsers.set(engine, engine.launch({ headless: true }));
  const browser = await browsers.get(engine);
  const page = await browser.newPage({ viewport: { width, height: 900 }, colorScheme: query.includes('dark') ? 'dark' : 'light' });
  t.after(() => page.close());
  await withBrowserErrors(page, async () => {
    await page.goto(`${origin}/shell-status-test${query}`);
    await page.locator('.wm-head-seat button').waitFor();
    await page.evaluate(async () => {
      const family = getComputedStyle(document.querySelector('.wm-switch-btn')).fontFamily;
      await Promise.all([400, 500].map((weight) => document.fonts.load(`${weight} 12px ${family}`, 'Home Roadmap Journal Gym')));
      await document.fonts.ready;
    });
    await run(page);
  });
}
