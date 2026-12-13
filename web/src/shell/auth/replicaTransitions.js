// The order an account change takes across the device's replicas (`SyncReplicas`), each replica's own engine making its
// part. A sign-in binds them in turn and stops at the first question still due; a sign-out begins in every bound replica
// at once and finishes exactly the replicas its question asked of; a closure records itself in each. It remembers what
// this document began, the replicas its sign-in bound and the sign-outs it opened, so a Cancel undoes that alone.

// The sign-in decisions still due: those the answers leave open, and those answered for work that changed since, which
// the engine asks again (an answer that pins no work is given to the question as it stands).
function unanswered(result, answers) {
  return (result.due ?? []).filter((question) => {
    const pinned = answers.counted?.[question.product];
    return !answers.decisions?.[question.product] || (pinned !== undefined && JSON.stringify(pinned) !== JSON.stringify(question.counted));
  });
}

// One sign-out question for every replica a sign-out reaches: the unsent work they hold together, and each replica's own
// question (`parts`, `{ session, question }`), whose counted work the answer pins for that replica alone.
export function joinedSignOut(parts) {
  const total = (field) => parts.reduce((sum, { question }) => sum + (question[field] ?? 0), 0);
  const pending = total('pending');
  return { complete: false, unsent: total('unsent'), ready: total('ready'), sent: total('sent'),
    counted: parts.flatMap(({ question }) => question.counted), ...(pending ? { pending } : {}), parts };
}

// `room` is the document's side of a replica's sign-out: `signOutFence(next)`, the synchronous check its commit passes
// only while the document's data is the one it began under, and `cleanupDevice(session, next, navigation)`, the cleanup
// a finished sign-out owes, its products' `forgetDevice` among it.
export class ReplicaTransitions {
  constructor({ replicas, seat, questions, room }) {
    this.replicas = replicas;
    this.seat = seat;
    this.questions = questions;
    this.room = room;
    // The sign-in under way: who signs in, the answers given so far, the room's revision it settles, and the replicas it
    // bound itself.
    this.pending = null;
    // The sign-out this document began: whose it is, and the replicas whose sign-out it opened.
    this.leaving = null;
  }

  // A sign-in of `me` from its start, under the room's `revision`. It answers `{ complete: true, user, revision }` once
  // every replica its rails let speak is bound, else `{ complete: false, question, failed }`: the question still due, in
  // its product's words, or none, and whether the sign-in failed rather than asked.
  async signIn(me, revision) {
    this.pending = { user: me, decisions: {}, counted: {}, revision, bound: [] };
    return this.bind();
  }

  // A read of the account found `me` signed in: the sign-in of `me` under way goes on with its answers, else one begins.
  async continueSignIn(me, revision) {
    if (this.pending?.user.id !== me.id) return this.signIn(me, revision);
    this.pending = { ...this.pending, revision };
    return this.bind();
  }

  // The person answered a sign-in question with `choice`, for the work it counted.
  async answerSignIn(question, choice) {
    this.pending = { ...this.pending,
      decisions: { ...this.pending.decisions, [question.product]: choice },
      counted: { ...this.pending.counted, [question.product]: question.counted } };
    return this.bind();
  }

  // A read of the account found no one signed in: the sign-in under way has nothing left to bind.
  forgetSignIn() {
    this.pending = null;
  }

  // Each replica binds in turn with the answers given so far, which name their products and so reach the replica that
  // holds each; it stops at the first replica with a question still due. A replica whose rails serve another composition
  // is left as it is (`compositionStop`): its own hello's retry clears the stop, and the shell's refresh binds it then.
  async bind() {
    const { user } = this.pending;
    const others = this.replicas.bound().filter((session) => session.boundAccount() !== user.id);
    // A cookie replaced elsewhere cannot move another account's work to its successor.
    if (others.length) await this.keepAndSignOut(others, user.id);

    for (const session of this.replicas.sessions) {
      const { engine } = session;
      if (engine.compositionStop) continue;
      // A refresh of the account the replica is bound to changes no seat.
      const binding = !session.bound();
      if (binding) await this.seat.willChange(session);
      let result = await engine.signIn(user.id, this.answers());
      if (result.compositionStop) continue;

      if (!result.complete) {
        const automatic = (await Promise.all(unanswered(result, this.answers()).map(async (question) => {
          const answer = await this.questions.adoptionAnswer(engine, question);
          return answer ? [{ question, answer }] : [];
        }))).flat();
        if (automatic.length) {
          this.pending = { ...this.pending,
            decisions: { ...this.pending.decisions, ...Object.fromEntries(automatic.map(({ question, answer }) => [question.product, answer])) },
            counted: { ...this.pending.counted, ...Object.fromEntries(automatic.map(({ question }) => [question.product, question.counted])) } };
          result = await engine.signIn(user.id, this.answers());
        }
      }
      if (!result.complete) {
        const due = unanswered(result, this.answers())[0];
        return { complete: false, question: due ? { ...due, words: await this.questions.signInWords(engine, due) } : null,
          failed: !result.upgradeRequired && !result.due?.length };
      }

      if (binding && !this.pending.bound.includes(session)) this.pending = { ...this.pending, bound: [...this.pending.bound, session] };
    }

    const { revision } = this.pending;
    this.pending = null;
    return { complete: true, user, revision };
  }

  // A Cancel of the sign-in a question asks leaves the device as it was before it: every replica still holding it gives it
  // up, keeping the work from before unsent, and owes the account's credential its deletion; every replica it bound itself
  // signs out again, keeping what it took. Where no replica holds it any longer, another tab answered it first, and
  // nothing changes: false.
  async cancelSignIn() {
    if (!this.pending) return false;
    const { user, bound } = this.pending;
    this.pending = null;
    const gaveUp = await this.abandonSignIns(user.id);
    if (!gaveUp) return false;

    await this.keepAndSignOut(bound.filter((session) => session.boundAccount() === user.id));
    for (const { engine } of this.replicas.sessions) await engine.cleanupCredentials();
    return true;
  }

  // Begins this document's sign-out of the seat's account, in the seat's replica and every other bound to it, at once. It
  // answers the joined question in the words of the product whose work it all is, where that product words its own.
  async beginSignOut() {
    const account = this.replicas.seat.boundAccount();
    const leaving = [this.replicas.seat, ...this.replicas.bound().filter((session) => session !== this.replicas.seat)];
    const parts = await this.begin(leaving);
    this.leaving = { account, sessions: leaving };
    return this.questions.signOutWords(joinedSignOut(parts));
  }

  // The sign-out this document began is cancelled, in the replicas it opened it in alone.
  async cancelSignOut() {
    const sessions = this.leaving?.sessions ?? [];
    this.leaving = null;
    for (const { engine } of sessions) await engine.cancelSignOut();
  }

  // Finishes the sign-out the person answered with `choice`: exactly the replicas its question asked of (`parts`), each
  // with the work its own part pinned. Every part is read again first, committing nothing, so where the work of one
  // changed since, or a replica bound to the account since was never asked, the joined question is asked again before any
  // replica signs out. It answers `{ complete: true }` or that question, in its products' words.
  async finishSignOut(choice, question, { next = null, navigation = null } = {}) {
    const account = this.leaving?.account;
    const bound = this.replicas.bound();
    if (!account || bound.some((session) => session.boundAccount() !== account)
      || this.replicas.sessions.some(({ engine }) => engine.device.meta.deviceCleanup && engine.device.meta.deviceCleanup.previous !== account))
      throw new Error('account-changed-during-signout');

    const asked = question.parts.filter(({ session }) => bound.includes(session));
    const unasked = bound.filter((session) => !question.parts.some((part) => part.session === session));
    const previews = await Promise.all(asked.map(async ({ session, question: own }) =>
      ({ session, own, preview: await session.engine.previewSignOut({ choice, counted: own.counted }) })));
    if (unasked.length || previews.some(({ preview }) => !preview.complete)) {
      const begun = await this.begin(unasked);
      this.leaving.sessions.push(...unasked);
      const current = previews.map(({ session, preview }) => ({ session, question: { ...preview, complete: false } }));
      const order = (part) => this.replicas.sessions.indexOf(part.session);
      const parts = [...current, ...begun].sort((left, right) => order(left) - order(right));
      return this.questions.signOutWords(joinedSignOut(parts));
    }

    for (const [index, { session, own }] of previews.entries()) {
      const result = await this.finish(session, choice, own.counted, { next, navigation });
      // Work changed between the read and the finish: what is left is asked again.
      if (!result.complete) {
        const rest = previews.slice(index + 1).map((part) => ({ session: part.session, question: part.own }));
        return this.questions.signOutWords(joinedSignOut([{ session, question: result }, ...rest]));
      }
    }
    // A replica another tab signed out owes its cleanup too.
    for (const session of this.replicas.sessions) await this.room.cleanupDevice(session, next, navigation);
    await this.abandonSignIns(account);
    this.leaving = null;
    return { complete: true };
  }

  // Begins the closure of `account`, asked by its session `sessionId`: a sign-out in every replica bound to it, each
  // recording the closure, so a reload or another tab finishes it. One that cannot record it cancels the sign-outs this
  // began, and its failure stands.
  async beginClosure(account, sessionId) {
    const leaving = this.replicas.bound();
    await this.begin(leaving.filter((session) => !session.engine.releaseSignOut));
    this.leaving = { account, sessions: leaving };
    try {
      for (const session of leaving) await session.engine.recordAccountClosure(account, sessionId);
    } catch (error) {
      await this.cancelSignOut();
      throw error;
    }
  }

  // The server refused the closure asked by `sessionId`: every replica recording it forgets it and cancels its sign-out.
  async refuseClosure(sessionId) {
    const closing = this.replicas.sessions.filter(({ engine }) => engine.device.meta.closingAccount?.sessionId === sessionId);
    this.leaving = null;
    for (const { engine } of closing) {
      await engine.clearAccountClosure(sessionId);
      await engine.cancelSignOut();
    }
  }

  // The closed `account` leaves every replica bound to it, its work discarded without a second question, and each replica
  // deletes the credential it owes and forgets the closure asked by `sessionId`.
  async finishClosure(account, sessionId) {
    const leaving = this.replicas.bound().filter((session) => session.boundAccount() === account);
    for (const session of leaving) await this.finish(session, 'discard', undefined);
    await this.abandonSignIns(account);
    this.leaving = null;
    for (const { engine } of this.replicas.sessions) {
      if (engine.device.meta.clearCredential !== account) continue;
      await engine.cleanupCredentials();
      if (engine.device.meta.clearCredential === account) throw new Error('account-closure-cleanup-unavailable');
    }
    for (const { engine } of this.replicas.sessions) await engine.clearAccountClosure(sessionId);
  }

  // Every one of `sessions` signs out with Keep, which asks nothing: a cookie replaced or ended elsewhere leaves the
  // account's work with its dormant replica. `next` is the account the browser holds now, or null.
  async keepAndSignOut(sessions, next = null) {
    const accounts = new Set(sessions.map((session) => session.boundAccount()));
    for (const session of sessions) await this.finish(session, 'keep', undefined, { next });
    for (const account of accounts) await this.abandonSignIns(account);
  }

  // Begins the sign-out of each of `sessions` at once, each after its products' `signOutBegins`, so their flushes wait
  // together. One that cannot begin cancels the ones that did, and its failure stands; else it answers their questions.
  async begin(sessions) {
    const outcomes = await Promise.allSettled(sessions.map(async (session) => {
      await this.questions.signOutBegins(session);
      return { session, question: await session.engine.beginSignOut() };
    }));
    const begun = outcomes.filter(({ status }) => status === 'fulfilled').map(({ value }) => value);
    const failed = outcomes.find(({ status }) => status === 'rejected');
    if (failed) {
      for (const { session } of begun) await session.engine.cancelSignOut();
      throw failed.reason;
    }

    return begun;
  }

  // One replica's sign-out finishes with `choice` and the work its part pinned (`counted`, none for a Keep or a closure),
  // after its products' `seatWillChange`, behind the document's fence, and owes its device cleanup.
  async finish(session, choice, counted, { next = null, navigation = null } = {}) {
    await this.seat.willChange(session);
    const beforeSignOutCommit = this.room.signOutFence(next);
    const forgetDeviceRows = await this.questions.signOutForgets(session);
    const result = await session.engine.finishSignOut({ choice, counted, deviceCleanup: true, forgetDeviceRows, beforeSignOutCommit });
    if (!result.complete) return result;

    await this.room.cleanupDevice(session, next, navigation);
    if (this.leaving) this.leaving.sessions = this.leaving.sessions.filter((each) => each !== session);
    return result;
  }

  // Every replica that never bound gives up the sign-in of `account` it still holds, so no start of its engine resumes it
  // once the account has left the device, and owes the deletion of its credential; it answers whether any held one.
  async abandonSignIns(account) {
    const given = await Promise.all(this.replicas.sessions.map(({ engine }) => engine.cancelSignIn(account)));
    return given.includes(true);
  }

  // The answers the sign-in under way gave so far: `{ decisions, counted }`, each keyed by product.
  answers() {
    return { decisions: this.pending.decisions, counted: this.pending.counted };
  }
}
