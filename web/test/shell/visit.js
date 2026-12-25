import { openCopy, pulled } from '../platform/sync/page.js';
import { signIn } from '../platform/sync/signIn.js';

// Leaves in this browser what an earlier visit of `account`'s would, from a page of it: every product's store of `replicas` signed
// in to the account, whoever held it signed out with Keep, and in `product`'s copy all that the test's server holds
// (`window.serve`).
export async function leaveVisit(replicas, { account, product }) {
  for (const session of replicas.sessions) {
    const copy = await openCopy({ product: session.product, storeName: session.storeName, online: true });
    const { engine } = copy;

    if (engine.getSnapshot().state === 'bound') {
      await engine.beginSignOut();
      await engine.finishSignOut({ choice: 'keep' });
    }
    await signIn(engine, account);

    if (session.product === product) await pulled(copy, `self/${product}`);
    engine.close();
  }
}
