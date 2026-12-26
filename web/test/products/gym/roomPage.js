import { createElement } from 'react';
import { createRoot } from 'react-dom/client';
import { SyncReplicasContext } from '/src/platform/sync/react.js';
import { StoreName } from '/src/platform/sync/store.js';
import { heldReplicas, standIn } from '/test/platform/sync/face.js';
import { connect, openCopy, pulled } from '/test/platform/sync/page.js';
import { signIn } from '/test/platform/sync/signIn.js';

// Draws a gym room, `element`, in the browser over the copy in its store `name`, signed in as A and off line. The first page
// of that store signs in and takes all the server holds; a later one finds it there. `window.copy` is the copy (`openCopy`),
// `window.engine` its engine as the room is handed it, whose commits a test may stand in for, and `window.connect` takes the browser
// off line and back.
export async function openRoom({ name, prepare = () => {}, telemetry }, element) {
  const copy = await openCopy({ product: 'gym', storeName: new StoreName(name), ...(telemetry && { telemetry }) });
  prepare(copy.engine);

  if (copy.engine.getSnapshot().state === 'bound') {
    await copy.engine.start();
  } else {
    await signIn(copy.engine, 'A');
    await pulled(copy, 'self/gym');
  }

  const engine = standIn(copy.engine, ['commit']);
  const replicas = heldReplicas('gym', engine, { signedIn: true, account: 'A', online: false });
  const reactRoot = createRoot(document.getElementById('root'));
  Object.assign(window, { copy, engine, connect, reactRoot });
  reactRoot.render(createElement(SyncReplicasContext.Provider, { value: replicas }, element));
}
