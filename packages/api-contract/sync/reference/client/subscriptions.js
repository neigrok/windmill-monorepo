// §7.9 subscriptions: product scopes, and a tree and overlay per governing record alive in drawn or in
// stored, plus explicit opens and each bound open tree's own overlay. A subscribe
// clears a known not-found scope, so its next pull boots it, and answers `gone` for a scope known gone,
// whose death is final; leaving the set forgets the scope and resolves its acked entries (§8.1). And
// the scopes in doubt, with their re-pull backoff.

import { moveEntry } from '../core/machines.js';
import { isAlive } from '../core/rows.js';
import { drawn, stored } from './views.js';
import { endScopeProjections } from './puller.js';
import { effectsOf } from './projections.js';
import { ProductShare } from './share.js';

export function subscriptionsOf(replica, registry, products, opened = []) {
  const bound = replica.meta.state === 'bound';
  const scopes = bound ? products.map((product) => `self/${product}`) : [];
  const governing = registry.governingType;
  if (governing) {
    const productScope = `self/${registry.productOfScopeKind(governing.scope)}`;
    if (scopes.includes(productScope)) {
      const alive = new Set();
      for (const view of [drawn(replica, registry, productScope), stored(replica, registry, productScope)]) {
        for (const record of view.values()) if (record.t === governing.type && isAlive(record)) alive.add(record.id);
      }
      for (const id of [...alive].sort()) scopes.push(`tree/${id}`, `self/overlay/${id}`);
    }
  }
  for (const scope of opened) {
    const tree = registry.scopeKindOf(scope) === 'tree';
    if ((!bound && !tree) || replica.known[scope]) continue;
    scopes.push(scope);
    if (bound && tree) scopes.push(`self/overlay/${scope.slice('tree/'.length)}`);
  }
  const own = ProductShare.declaredBy(registry);
  if (bound) for (const entry of replica.entries().filter((candidate) => own.holdsEntry(candidate))) {
    for (const projection of entry.predictions ?? []) if (!projection.covered) scopes.push(projection.scope);
  }
  return [...new Set(scopes.filter((scope) => !replica.known[scope]))];
}

export function subscribe(replica, scope) {
  if (replica.known[scope] === 'gone') return 'gone';
  delete replica.known[scope];
  if (replica.meta.state === 'bound' && scope.startsWith('tree/')) {
    const overlay = `self/overlay/${scope.slice('tree/'.length)}`;
    if (replica.known[overlay] === 'not-found') delete replica.known[overlay];
  }
  return null;
}

// §7.9: before a reconcile, the `not-found` of every tree no product holds open (`opened`, the tree or its overlay) and
// no entry writes, in the tree or its overlay, goes. It is all a tree the person may not read leaves, and once the tree is closed nothing needs
// its id on the device. A `gone` stays: it refuses a write into the account's own dead tree.
export function forgetClosedTrees(replica, opened) {
  const open = new Set(opened);
  const written = new Set(replica.entries().flatMap((entry) => effectsOf(entry).map(({ scope }) => scope)));
  for (const [scope, kind] of Object.entries(replica.known)) {
    const id = scope.split('/').pop();
    const scopes = [`tree/${id}`, `self/overlay/${id}`];
    if (kind !== 'not-found' || scopes.some((held) => open.has(held) || written.has(held))) continue;
    delete replica.known[scope];
  }
}

export function unsubscribe(replica, ctx, scope) {
  replica.forgetScope(scope);
  endScopeProjections(replica, ctx, scope);
}

// Unsubscribes every held scope no longer in `scopes`; an acked entry of a scope outside the set
// resolves, whether or not the replica ever pulled it. Ending one scope's projections may resolve a later entry
// of the same pass, which is then passed over. What belongs to a product the registry does not declare stays (§7.10).
export function reconcile(replica, ctx, scopes) {
  const own = ProductShare.declaredBy(ctx.registry);
  for (const scope of Object.keys(replica.cursors)) if (!scopes.includes(scope) && own.holdsScope(scope)) unsubscribe(replica, ctx, scope);
  for (const entry of replica.entries()) {
    if (entry.state !== 'acked' || replica.entry(entry.localId) !== entry || !own.holdsEntry(entry)) continue;
    if (entry.predictions) {
      for (const projection of entry.predictions) if (!scopes.includes(projection.scope)) endScopeProjections(replica, ctx, projection.scope);
    } else if (!scopes.includes(entry.scope)) moveEntry(replica, ctx.ended, entry, 'resolve');
  }
}

export function firstPullComplete(replica, scope, scopes) {
  if (!scopes.includes(scope)) return true;
  return replica.cursors[scope]?.booted === true;
}

// Appendix B's re-pull backoff: base, ceiling, and how long one unbroken stretch of following, not in
// doubt, must last to return the scope's k to 0.
export const REPULL = Object.freeze({ baseMs: 1000, ceilingMs: 30_000, settledMs: 30_000 });

// §7.9 scopes in doubt: when a scope an ignored end put in doubt is pulled again, and whether the live
// socket may follow it, as SenderWait models the sender's wait (§7.4). It models no socket and no
// timer: its caller tells it what the socket does, and asks which re-pulls are due. Times are the engine
// instance's monotonic ms, and `draw(bound)` answers the random sleep below `bound`.
export class Doubts {
  constructor(limits = REPULL) {
    this.limits = limits;
    this.scopes = new Map();
  }

  of(scope) {
    if (!this.scopes.has(scope)) this.scopes.set(scope, { k: 0, doubt: false, due: null, followedSince: null });
    return this.scopes.get(scope);
  }

  // The socket follows `scope` from `now`, not in doubt: a sub was sent, or a doubt ended while the scope
  // stayed followed (an ignored end in a page leaves the server's subscription as it was). A stretch of
  // following already under way goes on from where it began.
  followed(scope, now) {
    const state = this.of(scope);
    if (!state.doubt && state.followedSince === null) state.followedSince = now;
  }

  // A stretch of following, not in doubt, ends at `now`; one that lasted settledMs returns k to 0.
  endStretch(state, now) {
    if (state.followedSince !== null && now - state.followedSince >= this.limits.settledMs) state.k = 0;
    state.followedSince = null;
  }

  // The socket stopped following `scope` at `now`: an unsub, the socket's close, or a `gone` or
  // `not-found` frame as it arrives (§6.8), which ends the stretch before the end is handled.
  unfollowed(scope, now) {
    this.endStretch(this.of(scope), now);
  }

  // An ignored end (§7.5 step 2) at `now`. It ends any stretch still under way, returning k to 0 if that
  // stretch lasted settledMs. A scope not yet in doubt comes into doubt, and its first re-pull is
  // scheduled.
  end(scope, now, draw) {
    const state = this.of(scope);
    this.endStretch(state, now);
    if (state.doubt) return;
    state.doubt = true;
    this.schedule(state, now, draw);
  }

  schedule(state, now, draw) {
    state.due = now + draw(Math.min(this.limits.ceilingMs, this.limits.baseMs * 2 ** state.k));
    state.k += 1;
  }

  // The scopes whose re-pull is due by `now`, taken: each is scheduled again only when its re-pull ends
  // with the scope still in doubt.
  due(now) {
    const taken = [];
    for (const [scope, state] of this.scopes) {
      if (state.doubt && state.due !== null && state.due <= now) {
        state.due = null;
        taken.push(scope);
      }
    }
    return taken.sort();
  }

  // A re-pull of `scope` ended at `now` (answered, failed or unanswered); still in doubt, the scope's
  // next re-pull is scheduled.
  repulled(scope, now, draw) {
    const state = this.of(scope);
    if (state.doubt && state.due === null) this.schedule(state, now, draw);
  }

  // A rows page of `scope` was applied: its doubt ends, and the socket may follow it again.
  rows(scope) {
    const state = this.of(scope);
    state.doubt = false;
    state.due = null;
  }

  mayFollow(scope) {
    return !this.of(scope).doubt;
  }

  // `scope` left the subscription set: its doubt and its k go.
  left(scope) {
    this.scopes.delete(scope);
  }

  // A sign-in, a sign-out or a re-identify of the active replica (§7.12) ends every doubt and returns
  // every k to 0, whether or not its id changed.
  clear() {
    this.scopes.clear();
  }
}
