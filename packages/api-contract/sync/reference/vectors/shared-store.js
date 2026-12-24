// refusal/server-wait.json and refusal/upgrade.json (§2.5 A shared store): the server's wait and the upgrade stop as
// rows of a store several engine instances open, which every instance obeys. The answers are written by hand, in the
// shapes the reference server gives them (§9.3, §9.6).

import { freshMeta } from '../client/replica.js';
import { registry, row, st } from './fixtures.js';
import { settle, stepsVector } from './steps.js';

const REPLICA = 'rp_00000000000000000000000000000001';
const CARDS = [1, 2].map((k) => row({ t: 'card', id: `card000${k}`, life: ['alive', st(1000 + k)], born: st(1000 + k), f: { title: [`Card ${k}`, st(1000 + k)] }, seq: k }));

const bound = () => settle({ active: REPLICA, replicas: [{ meta: freshMeta(REPLICA, 'bound', 'A'), confirmed: { 'self/probe': CARDS } }] });
const shared = (name, steps, extra = {}) => stepsVector(name, { device: bound(), shared: true, ...extra, steps });

const rename = (id, title, deviceNow) => ({ op: 'commit', scope: 'self/probe', changes: [{ op: 'update', t: 'card', id, f: { title } }], deviceNow });
const push = (deviceNow, extra = {}) => ({ op: 'push', deviceNow, ...extra });
const pull = (deviceNow, extra = {}) => ({ op: 'pull', scopes: ['self/probe'], deviceNow, ...extra });
const answered = (status, body, deviceNow, extra = {}) => ({ op: 'pushResponse', deviceNow, response: { status, body }, ...extra });
const at = (serverTime) => ({ serverTime, epoch: 'ep-1' });
const unavailable = (retryAfterMs, deviceNow) => answered(503, { ...at(deviceNow), error: 'unavailable', retryAfterMs }, deviceNow);
const hello = (status, body, deviceNow) => ({ op: 'hello', deviceNow, response: { status, body: { ...at(deviceNow), ...body } } });

function serverWaits() {
  const first = { n: 1, s: 'ok', seq: 3 };
  const retry = (retryAfterMs, deviceNow, as = 'A') => answered(200, { ...at(deviceNow), as, lastN: 1, results: [first], retry: { n: 2, retryAfterMs } }, deviceNow);
  const two = [rename('card0001', 'One', 5000), rename('card0002', 'Two', 5001), push(5002)];
  return [
    shared('a 503 stores the instant its wait ends, and no push starts before it',
      [rename('card0001', 'One', 5000), push(5000), unavailable(1000, 5020), push(6019), push(6020)]),
    shared('a retry stores its wait too: the entries from its n stay sent, and go again once it ends',
      [...two, retry(500, 5020), push(5519), push(5520)]),
    shared('a wait of zero asks nothing: the retry stores no instant, and the next push goes at once',
      [...two, retry(0, 5020), push(5020)]),
    shared('a later answer that asks a shorter wait leaves the longer one standing',
      [rename('card0001', 'One', 5000), push(5000), unavailable(3000, 5020), unavailable(1000, 5030), push(8019), push(8020)]),
    shared('a 503 that names no wait stores none',
      [rename('card0001', 'One', 5000), push(5000), answered(503, {}, 5020), push(5020)]),
    shared('the wait stands through an engine start: the instance that starts obeys what another heard',
      [rename('card0001', 'One', 5000), push(5000), unavailable(1000, 5020), { op: 'engineStart', deviceNow: 5500 },
        hello(200, { as: 'A', schema: registry.version, minSchema: registry.minVersion, registry: registry.name }, 5500), push(6019), push(6020)],
      { actors: ['r_cccccccccccc'] }),
    shared('a pull answered 503 stores no wait for the sender',
      [pull(5000), { op: 'pullResponse', deviceNow: 5020, response: { status: 503, body: { ...at(5020), error: 'unavailable', retryAfterMs: 1000 } } },
        rename('card0001', 'One', 5030), push(5030)]),
    shared('a retry served as another account stores nothing: the answer pauses the replica and applies nothing',
      [...two, retry(500, 5020, 'B'), push(5520)]),
  ];
}

function upgradeStops() {
  const refused = (deviceNow) => ({ ...at(deviceNow), error: 'upgrade-required' });
  const stopped = [rename('card0001', 'One', 5000), push(5000), answered(426, refused(5020), 5020)];
  const named = { as: 'A', schema: registry.version, registry: registry.name };
  return [
    shared('a push answered 426 upgrade-required stops the build: the stop is stored, and neither a push nor a pull is sent',
      [...stopped, push(5030), pull(5030)]),
    shared('a bare 426 is a failure like any other: it stores no stop, and the push goes again',
      [rename('card0001', 'One', 5000), push(5000), answered(426, {}, 5020), push(5030)]),
    shared('a pull answered 426 upgrade-required stops the build too',
      [pull(5000), { op: 'pullResponse', deviceNow: 5020, response: { status: 426, body: refused(5020) } }, pull(5030)]),
    shared('a 200 hello whose minSchema is above the registry\'s version stops the build, and nothing of that hello applies',
      [hello(200, { ...named, minSchema: registry.version + 1 }, 5020), rename('card0001', 'One', 5030), push(5030)]),
    shared('a minSchema under another status is no verdict',
      [hello(503, { error: 'unavailable', minSchema: registry.version + 1 }, 5020), rename('card0001', 'One', 5030), push(5030)]),
    shared('a hello of another registry is that registry\'s stop, whatever its minSchema',
      [hello(200, { ...named, registry: 'other', minSchema: registry.version + 1 }, 5020)]),
    shared('the stop names the build it stopped: an engine of another app version is not held by it',
      [...stopped, push(5030), push(5030, { appVersion: '2' })]),
    shared('a stop another build hears takes the place of the first, whose build is held no longer',
      [...stopped, push(5030, { appVersion: '2' }), answered(426, refused(5040), 5040, { appVersion: '2' }), push(5050, { appVersion: '2' }), push(5050)]),
  ];
}

export function files() {
  return { 'refusal/server-wait.json': serverWaits(), 'refusal/upgrade.json': upgradeStops() };
}
