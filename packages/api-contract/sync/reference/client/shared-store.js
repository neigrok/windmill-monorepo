// §2.5 A shared store: where several engine instances open one store (a browser's tabs, §7.8), whatever holds a replica's
// sender back is a row, so an instance that did not hear it obeys it too: the server's wait (§7.4), the upgrade stop
// (§7.5) and the open sign-out (§7.10, signout-session.js). An engine alone on its store may keep them in memory. The web's
// engine writes rows of its own shape for these until it runs the client library (sync-client.md §12).

import { helloStop } from './sender.js';
import { signOutHolds } from './signout-session.js';

// §7.4 server-requested wait: a 503's or an authenticated retry's `retryAfterMs`, from the response's receipt. The replica
// keeps the latest instant asked, on the device's clock, and a wait of zero asks nothing.
export function keepServerWait(replica, ctx, response) {
  const { status, body } = response;
  if (status === 200 && replica.isUnauthenticated(response)) return;
  const asked = status === 503 ? body?.retryAfterMs : status === 200 ? body?.retry?.retryAfterMs : undefined;
  if (Number.isSafeInteger(asked)) keepWait(replica, ctx, asked);
}

// §7.4 The wait after a lone refusal is kept as one the server asked for.
export function keepWait(replica, ctx, asked) {
  if (asked <= 0) return;
  replica.meta.pushRetryAt = Math.max(replica.meta.pushRetryAt ?? 0, ctx.deviceNow + asked);
}

// Whether the stored stop names this build: the app version and the registry version the server refused.
export function upgradeStopped(device, ctx) {
  const stop = device.meta.upgradeStop;
  return stop !== undefined && stop.appVersion === ctx.appVersion && stop.schema === ctx.registry.version;
}

// §7.5: the server's `426 upgrade-required`, read from the body of any request's answer, and a `200` hello of this
// registry whose `minSchema` is above its version (§9.2), stop the build that heard it. A bare `426` is a failure like any
// other, and a `minSchema` under another status is no verdict. Answers whether the answer stopped the build.
export function hearUpgrade(device, ctx, endpoint, response) {
  const { status, body } = response;
  const refused = status === 426 && body?.error === 'upgrade-required';
  const outgrown = endpoint === 'hello' && status === 200 && helloStop(ctx.registry, response) === null
    && Number.isSafeInteger(body.minSchema) && body.minSchema > ctx.registry.version;
  if (!refused && !outgrown) return false;

  device.meta.upgradeStop = { appVersion: ctx.appVersion, schema: ctx.registry.version };
  return true;
}

// Why the store holds the replica's sender back now, or null: no push starts while one of the three stands.
export function senderHold(device, replica, ctx) {
  if (upgradeStopped(device, ctx)) return 'upgrade';
  if (signOutHolds(device, ctx.deviceNow)) return 'sign-out';
  if (ctx.deviceNow < (replica.meta.pushRetryAt ?? 0)) return 'server-wait';
  return null;
}
