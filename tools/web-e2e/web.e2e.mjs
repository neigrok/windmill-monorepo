// The web app against the stack web_stack.py runs, in Chromium: what a person makes signed out in each room joins the
// account they sign in to, a second browser of the account shows it and hears what the first adds, and signing out leaves
// nothing of it in the browser. Each browser fails the run on a console error and on an answer of 4xx or 5xx, but for the
// 401 that says no one is signed in.
import assert from 'node:assert/strict';
import { mkdirSync } from 'node:fs';
import { createRequire } from 'node:module';
import { after, test } from 'node:test';

const { chromium } = createRequire(new URL('../../web/package.json', import.meta.url))('playwright');

const ORIGIN = process.env.WM_WEB_E2E_ORIGIN;
const MAIL = process.env.WM_WEB_E2E_MAIL;
const SHOTS = process.env.WM_WEB_E2E_SHOTS;
const email = 'john@example.com';
mkdirSync(SHOTS, { recursive: true });

const browser = await chromium.launch();
const people = [];
after(async () => {
  for (const person of people) await person.shot('last');
  await browser.close();
});

// A browser of its own: its one page, and every fault the page met.
class Person {
  static async open(name) {
    const context = await browser.newContext({ viewport: { width: 1280, height: 800 } });
    context.setDefaultTimeout(30_000);
    people.push(new Person(name, await context.newPage()));
    return people.at(-1);
  }

  constructor(name, page) {
    this.name = name;
    this.page = page;
    this.faults = [];
    const signedOut = (url) => new URL(url, ORIGIN).pathname === '/v1/me';

    // The browser asks before it leaves a page with words not saved yet.
    page.on('dialog', async (dialog) => {
      this.faults.push(`asked: ${dialog.type()}`);
      await dialog.accept();
    });
    page.on('pageerror', (error) => this.faults.push(`thrown: ${error.message}`));
    page.on('console', (message) => {
      const { url } = message.location();
      if (message.type() === 'error' && !(signedOut(url) && message.text().includes('401'))) this.faults.push(`console: ${message.text()}`);
    });
    page.on('response', (response) => {
      const path = new URL(response.url()).pathname;
      if (response.status() >= 400 && !(signedOut(response.url()) && response.status() === 401)) {
        this.faults.push(`${response.status()} ${response.request().method()} ${path}`);
      }
    });
  }

  button(name) {
    return this.page.getByRole('button', { name, exact: true });
  }

  async visit(path) {
    await this.page.goto(ORIGIN + path);
  }

  async shot(name) {
    await this.page.screenshot({ path: `${SHOTS}/${this.name}-${name}.png` });
  }

  async plantRoadmap(title, step) {
    await this.visit('/app/roadmap#/app/new');
    await this.page.getByRole('textbox').first().fill(title);
    await this.page.keyboard.press('Enter');
    await this.addStep(step);
  }

  async addStep(name) {
    await this.button('New step').click();
    await this.page.getByRole('textbox', { name: 'Name', exact: true }).fill(name);
    await this.button('Create step').click();
    await this.button(name).waitFor();
  }

  async finishWorkout(movement) {
    await this.visit('/app/gym#/gym/routines');
    await this.button('Empty workout').click();
    await this.button(movement).click();
    await this.button('Log set').click();
    await this.button('Finish').click();
    await this.page.getByRole('heading', { name: 'Well done.' }).waitFor();
  }

  // The page is saved once typing pauses, so whoever leaves sooner is asked first. The click waits until the room takes one.
  async writePage(words) {
    await this.visit('/app/journal');
    await this.button('Leave off').click();
    await this.page.getByRole('textbox', { name: 'Write today' }).click();
    await this.page.keyboard.type(words);

    const deadline = Date.now() + 10_000;
    while (!(await this.kept()).everything.includes(words)) {
      assert.ok(Date.now() < deadline, 'the browser never kept the page written in it');
      await this.page.waitForTimeout(100);
    }
  }

  // The web signs in by the mailed link alone, opened in the browser that asked for it.
  async signIn() {
    await this.visit('/app/roadmap');
    await this.button('Sign in').click();
    await this.page.getByRole('dialog').getByRole('textbox').fill(email);
    await this.page.keyboard.press('Enter');
    await this.page.getByRole('heading', { name: 'Check your email' }).waitFor();

    const mailed = await fetch(`${MAIL}/links/${encodeURIComponent(email)}`);
    const { link } = await mailed.json();
    await this.page.goto(link);
    await this.button('Account — john').waitFor();
  }

  async signOut() {
    await this.button('Account — john').click();
    await this.page.getByRole('menuitem', { name: 'Sign out' }).click();
    await this.page.getByRole('dialog', { name: 'Sign out?' }).getByRole('button', { name: 'Sign out' }).click();
    await this.button('Sign in').waitFor();
  }

  // Every row a product keeps in the browser, and all the browser keeps, as text.
  async kept() {
    return this.page.evaluate(async () => {
      const settled = (request) => new Promise((resolve, reject) => {
        request.onsuccess = () => resolve(request.result);
        request.onerror = () => reject(request.error);
      });

      const rows = {};
      const everything = [JSON.stringify(localStorage), JSON.stringify(sessionStorage)];
      for (const { name } of await indexedDB.databases()) {
        const database = await settled(indexedDB.open(name));
        for (const store of database.objectStoreNames) {
          const values = await settled(database.transaction(store).objectStore(store).getAll());
          everything.push(JSON.stringify(values));
          if (store === 'rows') rows[name] = values.length;
        }
        database.close();
      }
      return { rows, everything: everything.join('\n') };
    });
  }
}

test('what is made signed out joins the account, reaches its other browser and leaves with the sign-out', { timeout: 180_000 }, async (t) => {
  const first = await Person.open('first');
  const second = await Person.open('second');
  const work = ['Learn to sail', 'Tie a bowline', 'A quiet morning.'];

  await t.test('signed out, each room keeps what is made in it', async () => {
    await first.plantRoadmap('Learn to sail', 'Tie a bowline');
    await first.finishWorkout('Deadlift');
    await first.writePage('A quiet morning.');
  });

  await t.test('signed in, all of it is in the account', async () => {
    const saved = ['roadmap', 'gym', 'journal'].map((product) => first.page.waitForResponse((response) =>
      new URL(response.url()).pathname === `/${product}/v1/sync/push` && response.ok()));
    await first.signIn();
    await Promise.all(saved);
    await first.shot('signed-in');
  });

  await t.test('a second browser of the account shows it', async () => {
    await second.signIn();
    await second.visit('/app/roadmap');
    await second.button('Tie a bowline').waitFor();
    await second.shot('roadmap');

    await second.visit('/app/gym');
    await second.page.getByRole('link', { name: 'Deadlift', exact: true }).waitFor();
    await second.shot('gym');

    await second.visit('/app/journal');
    await second.page.waitForFunction((words) => document.querySelector('textarea[aria-label="Write today"]')?.value === words, 'A quiet morning.');
    await second.shot('journal');
  });

  await t.test('an open browser hears what the other one adds', async () => {
    await second.visit('/app/roadmap');
    await second.button('Tie a bowline').waitFor();
    await first.addStep('Reef the main');
    await second.button('Reef the main').waitFor({ timeout: 10_000 });
  });

  await t.test('signed out again, nothing of the account is left in the browser', async () => {
    await first.signOut();
    for (const room of ['/app/roadmap', '/app/gym', '/app/journal']) await first.visit(room);
    await first.page.getByRole('textbox', { name: 'Write today' }).waitFor();
    await first.shot('signed-out');

    const { rows, everything } = await first.kept();
    assert.deepEqual(rows, { 'wm-sync/gym': 0, 'wm-sync/journal': 0, 'wm-sync/roadmap': 0 });
    assert.deepEqual([...work, 'Reef the main', email].filter((words) => everything.includes(words)), []);
  });

  assert.deepEqual({ first: first.faults, second: second.faults }, { first: [], second: [] });
});
