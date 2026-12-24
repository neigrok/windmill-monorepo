import { BrowserSyncEngine } from '../../../src/platform/sync/engine.js';

// What the app asks of an engine: `web/src` outside `platform/sync`, and the session and the React hooks that hold an
// engine for it. boundaries.test.js holds this list to the source.
export const asked = ['activeBinding', 'anonymousRecords', 'answered', 'askSignIn', 'beginSignOut', 'cancelSignIn', 'cancelSignOut',
  'clearAccountClosure', 'clearDeviceCleanup', 'close', 'closed', 'commit', 'commitAct', 'countedWrites', 'dismissNotice', 'dropDeviceRows',
  'endOwedSession', 'finishSignOut', 'freshness', 'getSnapshot', 'hearSession', 'holdsSession', 'knownSession', 'leader',
  'newGestureId', 'now', 'observe', 'observeEngine', 'observeNotices', 'onEvent', 'online', 'owedSession', 'previewSignOut',
  'pulledSinceStart', 'readDeviceRows', 'readInverseResult', 'readMetadata', 'recordAccountClosure', 'recordId', 'refresh', 'registry',
  'releaseReversibleAct', 'releaseSignOut', 'requestInverse', 'restoring', 'signIn', 'signInWork', 'signingOut', 'start',
  'subscribe', 'superseded', 'undo', 'unsubscribe'];

// What the app still takes from the engine's memory itself, which the suite may not (docs/foundation/sync-client.md §6.3).
export const taken = ['device', 'write'];

// An engine as the app holds one. The suite drives it through its ports and asks it nothing else: a name the app does not
// ask, a write or a replaced method throws.
export async function openEngine(options) {
  const engine = await BrowserSyncEngine.open(options);
  const refuse = (name) => { throw new Error(`the app asks no engine for ${String(name)}`); };
  const methods = new WeakMap();
  return new Proxy(engine, {
    get(_, name) {
      if (typeof name === 'symbol' || name === 'then') return undefined;
      if (!asked.includes(name)) return refuse(name);
      const value = engine[name];
      if (typeof value !== 'function') return value;
      if (!methods.has(value)) methods.set(value, value.bind(engine));
      return methods.get(value);
    },
    has: (_, name) => asked.includes(name),
    set: (_, name) => refuse(name),
    defineProperty: (_, name) => refuse(name),
    deleteProperty: (_, name) => refuse(name),
  });
}
