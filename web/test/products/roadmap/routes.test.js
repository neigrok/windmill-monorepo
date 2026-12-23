import test from 'node:test';
import assert from 'node:assert/strict';
import { roadmapRoutes } from '../../../src/products/roadmap/routes.js';

for (const [name, location] of [
  ['a share link', { hash: '#/t/t_shared', pathname: '/', search: '' }],
  ['the /t/ path', { hash: '', pathname: '/t/t_shared', search: '' }],
  ['the demo', { hash: '#/demo', pathname: '/', search: '' }],
  ['a roadmap on a path outside /app', { hash: '#/app/t_mine', pathname: '/', search: '' }],
]) {
  test(`${name} asks for the room chrome`, () => {
    assert.equal(roadmapRoutes.render(location).inRoom, true);
  });
}

test('Planted in public stays outside the room', () => {
  assert.equal(roadmapRoutes.render({ hash: '#/browse', pathname: '/', search: '' }).inRoom, undefined);
});

test('every roadmap room reads the device’s copy: the page of the person’s roadmaps stands, the shell asks roadmap’s sign-in and sign-out questions, hands it a joined roadmap’s new id and lets Coach end its turn as the seat changes, and no workflow sets a switch for the room', async () => {
  const { readdirSync, readFileSync } = await import('node:fs');
  const roadmaps = roadmapRoutes.render({ hash: '#/app/roadmaps', pathname: '/', search: '' });
  const workflows = new URL('../../../../.github/workflows/', import.meta.url);
  const setting = readdirSync(workflows).filter((name) => readFileSync(new URL(name, workflows), 'utf8').includes('VITE_ROADMAP_REPLICA_ROOM'));
  assert.deepEqual({ roadmaps: roadmaps.props, inRoom: roadmaps.inRoom, sync: Object.keys(roadmapRoutes.sync).sort(), setting },
    { roadmaps: {}, inRoom: true, sync: ['adoptionAnswer', 'mergeDeviceRow', 'renameDeviceKey', 'rewriteDeviceValue', 'seatWillChange', 'signInWords', 'signInWork', 'signOutBegins',
      'signOutForgets', 'signOutWords'], setting: [] });
  assert.equal(roadmapRoutes.render({ hash: '#/app/t_mine', pathname: '/', search: '' }).props.replica, undefined);
});
