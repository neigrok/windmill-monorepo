// The order an account change takes across the device's replicas (`SyncReplicas`), each replica's own engine making its
// part. A sign-in asks every replica what signed-out work it holds, puts one question for all of it, and binds them only
// once it is answered; a sign-out begins in every bound replica at once and finishes exactly the replicas its question
// asked of; a closure records itself in each. Which session the browser holds the stores themselves say, so a Cancel in any
// document stops the sign-in of it in every other; the sign-outs this document opened it remembers.

// One sign-in question for the signed-out work of every replica that holds some: each replica's own question (`parts`,
// `{ session, question }`), and all the work they count.
export function joinedSignIn(parts) {
  return { counted: parts.flatMap(({ question }) => question.counted), parts };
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
    // The sign-in under way: who signs in, by which session of the browser, the room's revision it settles, and the person's
    // `answers` so far, `{ choice, counted }` by product.
    this.pending = null;
    // The sign-out this document began: whose it is, and the replicas whose sign-out it opened.
    this.leaving = null;
  }

  // A read of the account found `user` signed in by `sessionId`: the sign-in of that session under way goes on with its
  // answers, else one begins. `heard` is whether every store took note of that session. It answers
  // `{ complete: true, user, revision }` once every replica is bound, else `{ complete: false, question, failed }`: the one
  // question still due, or none, and whether the sign-in failed rather than asked. One whose session a Cancel ended or
  // another followed, in any tab, answers `{ complete: false, superseded: true }`: only a new read of the account says who
  // is signed in.
  async signIn({ user, sessionId, heard }, revision) {
    const answers = this.pending?.sessionId === sessionId ? this.pending.answers : {};
    this.pending = { user, sessionId, heard, revision, answers };
    return this.bind();
  }

  // The person answered a sign-in question with `choice`, for the work each of its parts counted.
  async answerSignIn({ sessionId, parts }, choice) {
    if (this.pending?.sessionId !== sessionId) return { complete: false, superseded: true };
    this.answer(parts, choice);
    return this.bind();
  }

  answer(parts, choice) {
    const given = parts.map(({ question }) => [question.product, { choice, counted: question.counted }]);
    this.pending.answers = { ...this.pending.answers, ...Object.fromEntries(given) };
  }

  // A read of the account found no one signed in: the sign-in under way has nothing left to bind.
  forgetSignIn() {
    this.pending = null;
  }

  // Every replica not bound yet is asked first, at once, and nothing binds before each has answered and the person has
  // answered for all of them. Then they bind in turn, on this device alone, so no service holds one back.
  async bind() {
    const { user, sessionId, heard, revision } = this.pending;
    await this.readStores();
    if (this.replicas.sessions.every((session) => session.boundAccount() === user.id)) return this.settled(user, revision);
    if (!heard) return { complete: false, question: null, failed: true };
    if (!this.holdsSession(sessionId)) return { complete: false, superseded: true };

    // A cookie replaced elsewhere cannot move another account's work to its successor.
    const others = this.replicas.bound().filter((session) => session.boundAccount() !== user.id);
    if (others.length) await this.keepAndSignOut(others, user.id);

    const joining = this.replicas.sessions.filter((session) => !session.bound());
    const asked = await Promise.all(joining.map(async (session) => {
      await this.seat.willChange(session);
      return { session, ...await session.engine.askSignIn(sessionId) };
    }));
    if (asked.some(({ superseded }) => superseded)) return { complete: false, superseded: true };
    if (asked.some(({ due }) => !due)) return { complete: false, question: null, failed: asked.some(({ failed }) => failed) };

    const parts = asked.flatMap(({ session, due }) => due.map((question) => ({ session, question })));
    const automatic = await Promise.all(parts.map(async (part) => ({ part, choice: await this.questions.adoptionAnswer(part) })));
    for (const { part, choice } of automatic) if (choice) this.answer([part], choice);
    const due = parts.filter((part) => !this.answered(part));
    if (due.length) {
      const unasked = asked.flatMap(({ session, joins }) => joins.map((question) => ({ session, question })));
      const added = automatic.filter(({ choice }) => choice === 'add').map(({ part }) => part);
      const words = await this.questions.signInWords(due, [...unasked, ...added]);
      return { complete: false, question: { kind: 'signed-out', sessionId, joining, ...joinedSignIn(due), words }, failed: false };
    }

    // Work that came to any of them since it was asked is asked about too, while a Cancel still leaves everything as it was.
    const current = await Promise.all(asked.map(({ session, holdsRecords }) => session.engine.signInWork(holdsRecords)));
    if (!current.flat().every((question) => this.answered({ question }))) return this.bind();

    // Once the store that settles the sign-in is bound nothing more is asked, and work that comes to another joins the account.
    const settling = this.replicas.settling(joining);
    for (const { session, holdsRecords } of asked) {
      const result = await session.engine.signIn(sessionId, { holdsRecords, ...this.decisions(), asks: session === settling });
      if (result.superseded) return result;
      if (!result.complete) return this.bind();
    }
    return this.settled(user, revision);
  }

  // Every replica is bound to `user`: the sign-in under way is over.
  settled(user, revision) {
    this.pending = null;
    return { complete: true, user, revision };
  }

  // Whether the person answered for the work this part of the question counts now.
  answered({ question }) {
    const answer = this.pending.answers[question.product];
    return answer !== undefined && JSON.stringify(answer.counted) === JSON.stringify(question.counted);
  }

  // The answers as an engine takes them: `{ decisions, counted }`, each by product.
  decisions() {
    const answers = Object.entries(this.pending.answers);
    return { decisions: Object.fromEntries(answers.map(([product, { choice }]) => [product, choice])),
      counted: Object.fromEntries(answers.map(([product, { counted }]) => [product, counted])) };
  }

  // Every store as it stands now, another tab's writes included.
  async readStores() {
    await Promise.all(this.replicas.sessions.map(({ engine }) => engine.refresh()));
  }

  // Whether every store still knows `sessionId` as the session the browser holds.
  holdsSession(sessionId) {
    return this.replicas.sessions.every(({ engine }) => engine.holdsSession(sessionId));
  }

  // The person cancels the sign-in a question asks about: every replica it would bind owes the session its end, and the
  // browser's session ends. Where another tab's answer reached the store that settles it first, or the session ended already,
  // it answers false and changes nothing.
  async cancelSignIn({ sessionId, joining }) {
    this.pending = null;
    const settling = this.replicas.settling(joining);
    if (!await settling.engine.cancelSignIn(sessionId)) return false;

    for (const { engine } of joining.filter((session) => session !== settling)) await engine.cancelSignIn(sessionId);
    for (const { engine } of joining) await engine.endOwedSession();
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
    await this.seatWillChange(this.replicas.bound());

    const account = this.leaving?.account;
    const bound = this.replicas.bound();
    if (!account || bound.some((session) => session.boundAccount() !== account)
      || this.replicas.sessions.some(({ engine }) => (engine.cleanupOwed()?.account ?? account) !== account))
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
    this.leaving = null;
    return { complete: true };
  }

  // Begins the closure of `account`, asked by its session `sessionId`: a sign-out in every replica bound to it, each
  // recording the closure, so a reload or another tab finishes it. One that cannot record it cancels the sign-outs this
  // began, and its failure stands.
  async beginClosure(account, sessionId) {
    const leaving = this.replicas.bound();
    const holders = await Promise.all(leaving.map(({ engine }) => engine.signOutHolder()));
    await this.begin(leaving.filter((_, index) => holders[index] !== 'here'));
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
    const closing = this.replicas.sessions.filter(({ engine }) => engine.accountClosure()?.sessionId === sessionId);
    this.leaving = null;
    for (const { engine } of closing) {
      await engine.clearAccountClosure(sessionId);
      await engine.cancelSignOut();
    }
  }

  // The closed `account` leaves every replica bound to it, its work discarded without a second question, and each replica
  // ends the session it owes an end and forgets the closure asked by `sessionId`.
  async finishClosure(account, sessionId) {
    const leaving = this.replicas.bound().filter((session) => session.boundAccount() === account);
    await this.seatWillChange(leaving);
    for (const session of leaving) await this.finish(session, 'discard', undefined);
    this.leaving = null;
    for (const { engine } of this.replicas.sessions) {
      await engine.endOwedSession();
      if (engine.owedSession() !== null) throw new Error('account-closure-cleanup-unavailable');
    }
    for (const { engine } of this.replicas.sessions) await engine.clearAccountClosure(sessionId);
  }

  // Finishes a sign-out, or a change to another account, its page did not live to finish: with the seat signed out, every
  // replica still bound follows it, its work kept. It asks no server. Both take the seat's replica first, and so does the
  // sign-in another tab may be making now, so the seat's store is read last: one that reads signed out then was signed out
  // after the others were bound. It leaves a replica of the account whose session the seat's store holds, a sign-in under
  // way, and one that has heard of a later session since it was read.
  async finishCutSignOut() {
    const { seat } = this.replicas;
    const others = this.replicas.sessions.filter((session) => session !== seat);
    await Promise.all(others.map(({ engine }) => engine.refresh()));
    const bound = others.filter((session) => session.bound())
      .map((session) => ({ session, account: session.boundAccount(), knownSession: session.engine.knownSession() }));
    await seat.engine.refresh();

    if (seat.bound() || seat.engine.knownSession() === null) return;
    const leaving = bound.filter(({ account }) => account !== seat.engine.sessionAccount());
    await this.seatWillChange(leaving.map(({ session }) => session));
    for (const { session, knownSession } of leaving) await this.finish(session, 'keep', undefined, { knownSession });
  }

  // Every one of `sessions` signs out with Keep, which asks nothing: a cookie replaced or ended elsewhere leaves
  // the account's work with its dormant replica. `next` is the account the browser holds now, or null.
  async keepAndSignOut(sessions, next = null) {
    await this.seatWillChange(sessions);
    for (const session of sessions) await this.finish(session, 'keep', undefined, { next });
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

  // The products of `sessions` hear that their seat changes (`DeviceSeat.willChange`), all of them before the first store
  // leaves: another tab finishes the others as soon as one has.
  async seatWillChange(sessions) {
    await Promise.all(sessions.map((session) => this.seat.willChange(session)));
  }

  // One replica's sign-out finishes with `choice` and the work its part pinned (`counted`, none for a Keep or a closure),
  // behind the document's fence, and owes its device cleanup. A Keep asks nothing more
  // of a replica another tab signed out meanwhile, and one given the session the replica knew (`knownSession`) leaves a
  // replica that has heard of another since.
  async finish(session, choice, counted, { next = null, navigation = null, knownSession } = {}) {
    const account = session.boundAccount();
    if (choice === 'keep' && account === null) return { complete: true };

    const beforeSignOutCommit = this.room.signOutFence(next);
    const forgetDeviceRows = await this.questions.signOutForgets(session);
    const result = await session.engine.finishSignOut({ choice, counted, knownSession, deviceCleanup: true, forgetDeviceRows, beforeSignOutCommit }).catch(async (error) => {
      await session.engine.refresh();
      if (choice !== 'keep' || session.boundAccount() === account) throw error;
      return { complete: true };
    });
    if (!result.complete) return result;

    await this.room.cleanupDevice(session, next, navigation);
    if (this.leaving) this.leaving.sessions = this.leaving.sessions.filter((each) => each !== session);
    return result;
  }
}
