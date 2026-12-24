// What an earlier visit of `account`'s left in this browser, written by a page of it: every product's store of `replicas`
// signed in to the account, whoever held it signed out with Keep, and `rows` all that `product`'s copy holds of it.

import { BrowserSyncEngine } from '../../src/platform/sync/engine.js';
import * as registries from '../platform/sync/registries.js';
import { signIn } from '../platform/sync/signIn.js';

export async function leaveVisit(replicas, { account, product, rows }) {
  for (const session of replicas.sessions) {
    const engine = await BrowserSyncEngine.open({ registry: registries[session.product], storeName: session.storeName, document: null, window: null,
      navigator: { onLine: false, locks: navigator.locks, storage: navigator.storage },
      transport: { request() { throw new Error('a visit asks no service'); } }, telemetry: { failure() {}, event() {} } });

    if (engine.device.activeReplica.meta.state === 'bound') {
      await engine.beginSignOut();
      await engine.finishSignOut({ choice: 'keep' });
    }
    await signIn(engine, account);

    if (session.product === product) {
      const scope = `self/${product}`;
      await engine.write(null, (device) => {
        rows.forEach((row, index) => device.activeReplica.putConfirmed(scope, { ...row, seq: index + 1 }));
        device.activeReplica.cursors[scope] = { ...device.activeReplica.cursorOf(scope), booted: true };
      }, [scope]);
    }
    engine.close();
  }
}
