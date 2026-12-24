// Signs `engine`'s store in to `account` as the shell does: the end an earlier sign-out still owed is behind it, the store
// hears which session the browser holds, is asked what the sign-in would do with its signed-out work, and binds with the
// answers given (`decisions`, `counted`). Each call is a session of its own, which last pushed for `pushedReplica`. It
// imports nothing, so a page can load it too.

export async function signIn(engine, account, { decisions, counted, pushedReplica = null } = {}) {
  if (engine.owedSession() !== null) await engine.endOwedSession();
  // The suites outside this folder sign in with no connection too, where no end can be sent.
  if (engine.owedSession() !== null) await engine.write(null, (device) => { device.meta.session.state = 'ended'; });

  const sessionId = `ses_${crypto.randomUUID()}`;
  await engine.hearSession({ id: sessionId, account, pushedReplica });

  const asked = await engine.askSignIn(sessionId);
  if (!asked.due) return { complete: false, ...asked };

  return engine.signIn(sessionId, { holdsRecords: asked.holdsRecords, decisions, counted });
}
