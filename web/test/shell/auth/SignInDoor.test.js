import test from 'node:test';
import assert from 'node:assert/strict';
import { loadScreen, renderHook } from '../../products/gym/harness.mjs';

// A signed-out page the server bounced to `href`, with one history entry the door's claim replaces.
function bouncedTo(t, href) {
  const entry = { url: new URL(href), state: null };
  const listeners = new Map();
  const page = {
    get location() { return entry.url; },
    history: {
      get state() { return entry.state; },
      replaceState(state, unused, url) {
        entry.state = state;
        entry.url = new URL(url, entry.url);
      },
    },
    localStorage: { getItem: () => null, setItem() {}, removeItem() {} },
    setTimeout: () => 0,
    addEventListener(type, fn) { listeners.set(type, [...(listeners.get(type) ?? []), fn]); },
    removeEventListener(type, fn) { listeners.set(type, (listeners.get(type) ?? []).filter((each) => each !== fn)); },
  };
  const oldWindow = globalThis.window;
  const oldDocument = globalThis.document;
  globalThis.window = page;
  globalThis.document = { activeElement: null, body: { nodeType: 1 } };
  t.after(() => {
    globalThis.window = oldWindow;
    globalThis.document = oldDocument;
  });
  return page;
}

// The door the provider portals, as the words it opens with; null while it is shut.
async function doorOpened(t) {
  const dialog = await signInDialog(t, { status: 'signed-out' });

  return dialog && { reason: dialog.reason };
}

// The sign-in dialog's props as the provider portals it, over the account's context `auth`; null while the door is shut.
async function signInDialog(t, auth) {
  const { SignInDoorProvider } = await loadScreen('shell/auth/SignInDoor.jsx');
  const view = renderHook(t, () => SignInDoorProvider({ aiServices: { signInStarts() {} }, children: null }), { context: auth });

  return view.tree.props.children[1]?.children.props ?? null;
}

test('a sign-in bounced from an account still being deleted opens the door saying so, once', async (t) => {
  const page = bouncedTo(t, 'https://windmill.works/?signin=account-erasing');

  const door = await doorOpened(t);

  assert.deepEqual(door, { reason: {
    title: 'That account is still being deleted',
    line: 'Sign in again in a moment to start a new one.',
  } });
  assert.equal(page.location.href, 'https://windmill.works/');
});

test('a Google sign-in that did not finish opens the door saying so, once', async (t) => {
  const page = bouncedTo(t, 'https://windmill.works/?signin=google_failed');

  const door = await doorOpened(t);

  assert.deepEqual(door, { reason: {
    title: "Google sign-in didn't finish",
    line: 'Try Google again, or email yourself a link.',
  } });
  assert.equal(page.location.href, 'https://windmill.works/');
});

test('leaving for Google waits until every session an earlier sign-out owes its end is ended', async (t) => {
  const page = bouncedTo(t, 'https://windmill.works/?signin=google_failed');
  let end;
  const ended = new Promise((resolve) => { end = resolve; });
  const { onGoogle } = await signInDialog(t, { status: 'signed-out', endOwedSessions: () => ended });

  const leaving = onGoogle();
  await new Promise((resolve) => setImmediate(resolve));
  const waiting = page.location.href;
  end();
  await leaving;

  assert.deepEqual([waiting, new URL(page.location.href).pathname], ['https://windmill.works/', '/v1/auth/google/start']);
});
