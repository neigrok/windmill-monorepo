import test from 'node:test';
import assert from 'node:assert/strict';
import { coachHashOf, onCoachPage, roomHashOf } from '../../../../src/products/roadmap/coach/coachAddress.js';
import { appTarget } from '../../../../src/products/roadmap/routes.js';

test('Coach\'s page stands on its room\'s hash with one more segment, and the room beneath is the hash without it', () => {
  const hashes = ['#/app/t_sail', '#/app/t_sail?step=wind', '#/t/t_sail', '#/app/t_sail/coach', '#/app/t_sail/coach?step=wind', '#/t/t_sail/coach',
    '#/app/t_sail/coaching', '#/app/coach', '#/demo', ''];
  assert.deepEqual(hashes.map((hash) => [onCoachPage(hash), roomHashOf(hash), coachHashOf(hash)]), [
    [false, '#/app/t_sail', '#/app/t_sail/coach'],
    [false, '#/app/t_sail?step=wind', '#/app/t_sail/coach?step=wind'],
    [false, '#/t/t_sail', '#/t/t_sail/coach'],
    [true, '#/app/t_sail', '#/app/t_sail/coach'],
    [true, '#/app/t_sail?step=wind', '#/app/t_sail/coach?step=wind'],
    [true, '#/t/t_sail', '#/t/t_sail/coach'],
    [false, '#/app/t_sail/coaching', null],
    [false, '#/app/coach', '#/app/coach/coach'],
    [false, '#/demo', null],
    [false, '', null],
  ]);
});

test('the route table names the room\'s roadmap under a Coach page where Coach is on, and reads the segment as part of the id where it is off', () => {
  assert.deepEqual([
    appTarget('#/app/t_sail/coach?step=wind', { coach: true }).treeId,
    appTarget('#/t/t_sail/coach', { coach: true }).treeId,
    appTarget('#/app/t_sail', { coach: true }).treeId,
    appTarget('#/app/t_sail/coach', { coach: false }).treeId,
    appTarget('#/app/t_sail/coach').treeId,
  ], ['t_sail', 't_sail', 't_sail', 't_sail/coach', 't_sail/coach']);
});
