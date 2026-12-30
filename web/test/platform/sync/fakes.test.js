import assert from 'node:assert/strict';
import test from 'node:test';
import { environment } from './fakes.js';
import { openEngine } from './face.js';

// The fakes the suite judges an engine by, where one that said nothing would leave a fault unseen.

test('a disk refuses at the last moment: once every write is placed, those that later answers placed too, and a delete alone', async () => {
  const env = environment();
  const database = await new Promise((resolve, reject) => {
    const request = env.storage.open('shelf', 1);
    request.onupgradeneeded = () => request.result.createObjectStore('books');
    Object.assign(request, { onsuccess: () => resolve(request.result), onerror: reject });
  });
  const write = (place) => new Promise((resolve, reject) => {
    const transaction = database.transaction(['books'], 'readwrite');
    place(transaction.objectStore('books'));
    Object.assign(transaction, { oncomplete: resolve, onabort: () => reject(transaction.error) });
  });
  const books = () => new Promise((resolve) => {
    const kept = database.transaction(['books']).objectStore('books').getAllKeys();
    kept.onsuccess = () => resolve(kept.result);
  });
  await write((shelf) => shelf.put('Big book', 'big'));

  const placed = [];
  env.storage.on('commit', (transaction) => {
    transaction.objectStore('books').getAllKeys().onsuccess = ({ target }) => placed.push(target.result);
  });
  await write((shelf) => {
    shelf.put('Small book', 'small').onsuccess = () => {
      shelf.get('small').onsuccess = () => shelf.put('New book', 'new');
    };
  });
  await write((shelf) => shelf.delete('new'));
  assert.deepEqual(placed, [['big', 'new', 'small'], ['big', 'small']]);

  env.storage.on('commit', () => { throw new Error('the disk is full'); });
  await assert.rejects(write((shelf) => shelf.delete('big')), /the disk is full/);
  assert.deepEqual(await books(), ['big', 'small']);
  database.close();
});

test('reading a store nobody opened says so and makes none', async () => {
  const env = environment();
  for (const read of [env.device, env.closure, env.rowsAtRest]) await assert.rejects(read(), /no engine has opened this store/);
  assert.deepEqual(await env.indexedDB.databases(), []);

  const engine = await openEngine(env.options);
  assert.equal((await env.device()).activeReplica.id, engine.getSnapshot().replica);
  engine.close();
});

test('time passes no further than the last due thing, whatever still waits', async () => {
  const env = environment(), rung = [];
  env.timers.setTimeout(() => rung.push(env.timers.time), 500);
  await assert.rejects(env.passUntil(new Promise(() => {})), /nothing is due, and the work is not done/);
  assert.deepEqual(rung, [1500]);
  assert.equal(env.timers.time, 1500);
});
