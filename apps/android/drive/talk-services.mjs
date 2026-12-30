// The services that Talk speaks to, as far as its drive plays them: the account's, the journal's and the AI service's. They stand
// in a thread of their own, for a look at the screen holds a drive for seconds, and the app gives up a line on which nobody has
// answered it for two. Ten times a second they tell the drive what they have heard, and they say on a line what it bids them to.

import { parentPort } from 'node:worker_threads';

import { Account } from './account.mjs';
import { JournalRecords } from './journal-records.mjs';
import { LiveDoor } from './live-door.mjs';
import { Services } from './services.mjs';

const account = new Account();
const records = new JournalRecords();
const allowance = {
  tier: 'one', period: 'calendar_month_utc', limit: '7', used: '0', reserved: '0', remaining: '7', resetsAt: 1_801_440_000_000,
  budgetResetsAt: null, code: 'ok', capabilities: { text: { large: 'large', medium: 'medium', small: 'small' }, transcription: true },
};

// Talk waits until the journal's pages are here. The other products' records are with nobody, and nothing waits for them.
function answer(method, address, body, headers) {
  const [path] = address.split('?');
  const played = account.answer(method, path, body) ?? records.answer(method, path, body, headers);
  if (played) return played;

  const request = `${method} ${path}`;
  if (request === 'GET /v1/subscription') {
    return { status: 200, told: { windmillOne: true, environment: 'production', governing: null, others: [] } };
  }
  if (request === 'GET /v1/allowance') return { status: 200, told: allowance };
  if (request === 'GET /journal/v1/echoes') return { status: 200, told: { floorWaived: true, pagesWritten: 1, pages: [] } };

  return /^\/(gym|roadmap)\/v1\/sync\//.test(path) ? { status: 503, told: { error: 'unavailable' } } : null;
}

const live = new LiveDoor();
const services = new Services(null, answer, live);
await services.listen();

parentPort.on('message', ({ line, does, words }) => live.sessions[line][does](words));
setInterval(() => {
  const lines = live.sessions.map(({ sounds, isEnded, isClosed }) => ({ sounds, isEnded, isClosed }));
  parentPort.postMessage({ lines, pages: records.pages, told: services.told });
}, 100);
