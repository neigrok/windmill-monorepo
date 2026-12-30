import assert from 'node:assert/strict';

export function fixtureNodes(total) {
  return [
    { id: 'wind', label: 'Read the wind', prerequisites: [], color: 'sky' },
    ...Array.from({ length: total - 1 }, (_, index) => ({
      id: `step-${index}`,
      label: `Chart ${index}`,
      prerequisites: ['wind'],
      color: 'olive',
    })),
  ];
}

// A host that mounts a part of the room on a bare page makes the page the room: its body is the container the room's
// style sheets ask for the room's width (`st-room`, the room root's own in skilltree.css).
export const roomPage = '<body style="container: st-room / inline-size">';

export const beacon = `
export const SESSION_KEY_STORAGE = 'windmill:beacon:key';
export const DEV_OPT_IN_STORAGE = 'windmill:beacon:dev';
export function track(name, props) { (window.events ??= []).push({ name, props: props && JSON.parse(JSON.stringify(props)) }); }
export function reportError(error) { (window.reportedErrors ??= []).push(String(error)); }
export function routeFamily(route) { return route; }
`;

// New step's picker, by Add behind the line that says where the step lands.
export async function openPicker(page) {
  if (await page.locator('.st-board-draft-details').count() === 0) await page.locator('.st-board-draft-landing').click();
  await page.locator('.st-board-draft-add').click();
}

export async function formReturned(page, title = 'New step') {
  await page.locator('.st-board-picker').waitFor({ state: 'detached' });
  await page.waitForFunction(() => document.activeElement.matches('.st-board-draft-add'));
  assert.equal(await page.getByRole('dialog', { name: title, exact: true }).count(), 1);
}

// Answers what a page's engine asks (`pageReplicas.js`) from `server`, the reference server the test holds (`FakeTransport`), as
// the account the request names.
export async function answerSync(server, request, response) {
  const endpoint = new URL(request.url, 'http://localhost').pathname.split('/').at(-1);
  let text = '';
  for await (const chunk of request) text += chunk;

  server.account = request.headers['x-fixture-account'] || null;
  const { response: answer } = await server.request(endpoint, text ? JSON.parse(text) : null);
  response.writeHead(answer.status, { 'Content-Type': 'application/json' });
  response.end(JSON.stringify(answer.body));
}

const pageFailures = new WeakMap();

// The browser writes every 4xx to its console, and the account's read answers 401 wherever no one is signed in.
export const nobodySignedIn = (message) => /status of 401/.test(message.text()) && new URL(message.location().url).pathname === '/v1/me';

export async function withBrowserErrors(page, run) {
  if (!pageFailures.has(page)) {
    const failure = new Promise((resolve, reject) => {
      page.on('pageerror', reject);
      const consoleError = (message) => {
        if (message.type() === 'error' && !nobodySignedIn(message)) reject(new Error(message.text()));
      };
      page.on('console', consoleError);
      page.once('close', () => {
        page.off('pageerror', reject);
        page.off('console', consoleError);
        pageFailures.delete(page);
      });
    });
    failure.catch(() => {});
    pageFailures.set(page, failure);
  }
  return Promise.race([pageFailures.get(page), Promise.resolve().then(run)]);
}

// The fill an element draws once its change has landed, and the contrast of its label on it.
export const drawnFill = (locator) => locator.evaluate(async (element) => {
  await Promise.all(element.getAnimations().map((animation) => animation.finished));
  const style = getComputedStyle(element);
  const luminance = (colour) => colour.match(/[\d.]+/g).slice(0, 3).map((channel) => channel / 255)
    .map((channel) => (channel <= 0.04045 ? channel / 12.92 : ((channel + 0.055) / 1.055) ** 2.4))
    .reduce((sum, channel, index) => sum + channel * [0.2126, 0.7152, 0.0722][index], 0);
  const [light, dark] = [luminance(style.color), luminance(style.backgroundColor)].sort((a, b) => b - a);
  return `${style.backgroundColor} ${((light + 0.05) / (dark + 0.05)).toFixed(2)}`;
});

const imported = Date.parse('2026-10-20T09:00:00Z');
export const learnToSailNodes = [
  { id: 'course', label: 'Choose a sailing course', prerequisites: [], color: 'terracotta', createdMs: imported },
  { id: 'parts', label: 'Name the boat parts', prerequisites: ['course'], color: 'sky', createdMs: imported },
  { id: 'rig', label: 'Rig the boat', prerequisites: ['parts'], color: 'terracotta', createdMs: imported },
  { id: 'bowline', label: 'Tie a bowline', prerequisites: ['parts'], color: 'olive', createdMs: Date.parse('2026-10-22T10:00:00Z') },
  { id: 'wind', label: 'Read the wind', prerequisites: ['parts'], color: 'sky', createdMs: Date.parse('2026-10-21T10:00:00Z') },
  { id: 'dock', label: 'Leave the dock', prerequisites: ['rig', 'wind'], color: 'terracotta', createdMs: imported },
  { id: 'triangle', label: 'Sail a triangle', prerequisites: ['dock'], color: 'olive', createdMs: imported },
  { id: 'solo', label: 'Sail solo', prerequisites: ['triangle', 'bowline'], color: 'gold', createdMs: imported },
];

export const boardEvents = (page) => page.evaluate(() => (window.events ?? []).map(({ name, props }) => `${name} ${JSON.stringify(props)}`));
export const focusedBoardStep = (page) => page.evaluate(() => {
  const element = document.activeElement;
  return element.querySelector('.st-board-card-title')?.textContent ?? element.textContent;
});

// Each column as one line: its name, then its cards' titles, or what an emptied column says and its way out.
export const boardColumns = (page) => page.evaluate(() => [...document.querySelectorAll('[data-column]')].map((column) => {
  const cards = [...column.querySelectorAll('.st-board-card-title')].map((title) => title.textContent);
  const empty = column.querySelector('.st-board-column-empty, .st-board-pane-empty');
  const said = empty ? [`“${empty.querySelector('p').textContent}” · ${empty.querySelector('button').textContent}`] : [];
  return `${column.dataset.column}: ${[...cards, ...said].join(', ')}`;
}));
