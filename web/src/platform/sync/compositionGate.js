import { helloNamesComposition } from '../../../../packages/api-contract/sync/reference/core/composition.js';
import { SenderWait } from '../../../../packages/api-contract/sync/reference/client/sender.js';

// Whether a store may send more than hello, held in memory alone. From composition version 17 a start waits for a 200
// hello that names the composition, and a hello naming another composition, or none, stops the whole store until one
// names it. The store's hello is due at once on a start, a foreground and a reconnect, and after the sender's backoff
// otherwise; the engine arms the timer that says it.
export class CompositionGate {
  constructor(registry, limits) {
    this.registry = registry;
    this.retry = new SenderWait(limits);
    this.waiting = false;
    this.stop = null;
    this.greeting = false;
  }

  start(now) {
    this.waiting = helloNamesComposition(this.registry);
    this.retry.kick(now);
  }

  holds() {
    return this.waiting || this.stop !== null;
  }

  // Whether the store's hello is due at `now`: the gate holds, and no hello of its own is under way.
  due(now) {
    return this.holds() && !this.greeting && this.retry.due(now);
  }

  // When the next hello is due, as the monotonic clock reads.
  dueAt() {
    return this.retry.until;
  }

  // A hello named another composition, or none: true when this begins the stop, which is filed once.
  stopped(stop) {
    const began = this.stop === null;
    this.stop = stop;
    return began;
  }

  // A 200 hello named the composition: true when the gate held requests back, which may go now.
  named(now) {
    const held = this.holds();
    this.waiting = false;
    this.stop = null;
    this.retry.kick(now);
    return held;
  }

  kick(now) {
    this.retry.kick(now);
  }

  backoff(now, draw) {
    this.retry.backoff(now, draw);
  }
}
