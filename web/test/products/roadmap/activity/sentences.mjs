// Every act the feed can tell, as a page in the language of argv[2] words it: what an agent did, then the same act with
// nobody to name. A page's language is read once as its modules load, so each language takes a process of its own.
import { register } from 'node:module';

const [, , locale] = process.argv;
Object.defineProperty(globalThis, 'navigator', { value: { languages: [locale] } });
globalThis.document = {};

register('../../../jsxLoader.mjs', import.meta.url);
const React = (await import('react')).default;
const { renderToStaticMarkup } = await import('react-dom/server');
const { ActivityEvent } = await import('../../../../src/products/roadmap/activity/ActivityLog.js');
const { EventSentence } = await import('../../../../src/products/roadmap/activity/grammar.jsx');

const big = { nodeId: 'big', label: 'Big task', kind: 'sky' };
const small = { nodeId: 'small', label: 'Small task', kind: 'plum' };
const link = { ...small, from: big };
const build = { kindId: 'build', label: 'Build', kind: 'olive' };
const unnamed = { kindId: 'k1', label: '', kind: 'gold' };
const one = (verb, told) => ({ verb, count: 1, named: [told] });
const many = (verb, count, told) => ({ verb, count, named: [told, { ...told, nodeId: 'other', kindId: 'other' }] });

const STEP_VERBS = ['added', 'removed', 'renamed', 'described', 'recolored'];
const LINK_VERBS = ['linked', 'unlinked'];
const KIND_VERBS = ['added-kind', 'removed-kind', 'renamed-kind'];
const COUNTS = [2, 5, 21];
const acts = [
  ...STEP_VERBS.map((verb) => [one(verb, big)]),
  ...LINK_VERBS.map((verb) => [one(verb, link)]),
  ...KIND_VERBS.map((verb) => [one(verb, build)]),
  [one('added-kind', unnamed)],
  [one('changed-guide', { label: '', kind: '' })],
  [one('renamed-roadmap', { label: 'Big plan', kind: '' })],
  ...STEP_VERBS.flatMap((verb) => COUNTS.map((count) => [many(verb, count, big)])),
  ...LINK_VERBS.flatMap((verb) => COUNTS.map((count) => [many(verb, count, link)])),
  ...KIND_VERBS.map((verb) => [many(verb, 2, build)]),
  [one('renamed', big), one('described', big)],
  [one('renamed', big), one('described', big), one('recolored', big), one('linked', { ...big, from: small })],
  [one('renamed-kind', build), one('described-kind', build), one('recolored-kind', build)],
  [one('renamed', big), one('described', small)],
  [one('renamed', big), many('described', 2, big)],
  [one('renamed-kind', build), one('described-kind', { kindId: 'learn', label: 'Learn', kind: 'gold' })],
  [one('renamed-roadmap', { label: '', kind: '' })],
  [one('added', big), one('described', big), one('linked', { ...big, from: small })],
  [one('added', big), many('described', 2, small), many('linked', 3, link)],
  [one('removed', big), one('described', small), one('changed-guide', { label: '', kind: '' })],
];
const said = (actor, changes) => renderToStaticMarkup(React.createElement(EventSentence, { event: new ActivityEvent({ id: 'e1', actor, at: 0, changes }) }))
  .replaceAll(/<[^>]*>/g, '');

process.stdout.write(acts.map((changes) => `${said('Big laptop', changes)}\n${said('', changes)}\n`).join('\n'));
