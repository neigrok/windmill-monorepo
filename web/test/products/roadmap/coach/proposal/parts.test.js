// The card, the list of changes, the diff drawing and the review bar as markup, over the boards' fixture: what each says in
// each state and what it offers. The review sheet, the Graph and the Board run in `preview.browser.test.js`.
import test from 'node:test';
import assert from 'node:assert/strict';
import { register } from 'node:module';
import { learnToSailNodes } from '../../browserFixture.js';
import { DONE, TREE, proposals } from './fixtures.js';

register('../../../../jsxLoader.mjs', import.meta.url);
const React = (await import('react')).default;
const { renderToStaticMarkup } = await import('react-dom/server');
const { ProposalCard } = await import('../../../../../src/products/roadmap/coach/proposal/ProposalCard.jsx');
const { ChangeList, ChangeSymbol } = await import('../../../../../src/products/roadmap/coach/proposal/Changes.jsx');
const { DiffDrawing } = await import('../../../../../src/products/roadmap/coach/proposal/DiffDrawing.jsx');
const { ReviewBar } = await import('../../../../../src/products/roadmap/coach/proposal/Review.jsx');
const { ProposalPreview } = await import('../../../../../src/products/roadmap/coach/proposal/ProposalPreview.js');
const { SkillTree } = await import('../../../../../src/products/roadmap/model/SkillTree.js');
const { default: BubbleLayoutEngine } = await import('../../../../../src/products/roadmap/layout/BubbleLayoutEngine.js');
const { Contract } = await import('../../../../platform/domain-kit/vectors.js');

// Markup with each icon as its name alone, so a line reads as what a person meets.
const markup = (element) => renderToStaticMarkup(element).replace(/<svg[^>]*class="lucide lucide-([a-z0-9-]+)[^"]*"[^>]*>.*?<\/svg>/g, '[$1]');
const card = (name, props = {}) => markup(React.createElement(ProposalCard, { title: 'Learn to sail', rows: proposals[name].rows, after: proposals[name].review?.after ?? null, ...props }));
const HEAD = '<span class="st-coach-proposal-thumb" aria-hidden="true"></span><span class="st-coach-proposal-names"><span class="st-coach-proposal-title">Learn to sail</span><span class="st-coach-proposal-count">4 suggested changes</span></span>';
const ROWS = [
  '<li class="st-coach-change"><div class="st-coach-change-head"><span class="st-coach-change-symbol st-coach-change-symbol--accent" aria-hidden="true">[plus]</span><span class="st-coach-change-title">Add Sail with an instructor</span></div>',
  '<dl class="st-coach-change-facts"><div class="st-coach-change-fact"><dt>Kind</dt><dd>Build</dd></div><div class="st-coach-change-fact"><dt>Requires</dt><dd>Sail a triangle</dd></div></dl></li>',
  '<li class="st-coach-change"><div class="st-coach-change-head"><span class="st-coach-change-symbol st-coach-change-symbol--accent" aria-hidden="true">[link2]</span><span class="st-coach-change-title">Sail solo follows the new step</span></div>',
  '<dl class="st-coach-change-facts"><div class="st-coach-change-fact"><dt>Requires</dt><dd>Sail with an instructor</dd></div><div class="st-coach-change-fact"><dt>Removes</dt><dd>Link from Sail a triangle</dd></div></dl>',
  '<p class="st-coach-change-footer">Removing this link loses no progress. Sail solo unlocks nothing.</p></li>',
  '<li class="st-coach-change"><div class="st-coach-change-head"><span class="st-coach-change-symbol st-coach-change-symbol--accent" aria-hidden="true">[pencil]</span><span class="st-coach-change-title">Rewrite Rig the boat’s description</span></div></li>',
].join('');
const LIST = `<ul class="st-coach-changes" tabindex="-1">${ROWS}</ul>`;

test('ProposalCard — pending beside the room: the roadmap, the count, its first three changes and the rest\'s count, then Reject and Review, Review trailing', () => {
  assert.equal(card('four', { docked: true }), [
    '<article class="st-coach-proposal st-coach-proposal--docked">',
    `<div class="st-coach-proposal-head">${HEAD}</div>`,
    LIST,
    '<div class="st-coach-proposal-foot"><button type="button" class="st-coach-proposal-more" aria-expanded="false">and 1 more</button>',
    '<div class="st-coach-proposal-decide"><button type="button" class="st-coach-button">Reject</button>',
    '<button type="button" class="st-coach-button st-coach-button--fill" aria-pressed="false">Review</button></div></div>',
    '</article>',
  ].join(''));
});

test('ProposalCard — full width its head opens the review too; while its review is open it reads Reviewing', () => {
  assert.equal(card('four'), [
    '<article class="st-coach-proposal">',
    `<button type="button" class="st-coach-proposal-head">${HEAD}[chevron-right]</button>`,
    LIST,
    '<div class="st-coach-proposal-foot"><button type="button" class="st-coach-proposal-more" aria-expanded="false">and 1 more</button>',
    '<div class="st-coach-proposal-decide"><button type="button" class="st-coach-button">Reject</button>',
    '<button type="button" class="st-coach-button st-coach-button--fill" aria-pressed="false">Review</button></div></div>',
    '</article>',
  ].join(''));
  const reviewing = card('four', { docked: true, reviewing: true });
  assert.ok(reviewing.startsWith('<article class="st-coach-proposal st-coach-proposal--docked is-reviewing">'));
  assert.ok(reviewing.endsWith('<button type="button" class="st-coach-button">Reject</button><button type="button" class="st-coach-button st-coach-button--soft" aria-pressed="true">Reviewing</button></div></div></article>'));
});

test('ProposalCard — decided, it keeps its changes, offers nothing and says its outcome once under them', () => {
  const said = Object.fromEntries(['applied', 'undone', 'rejected', 'stale', 'replaced'].map((outcome) => {
    const html = card('four', { docked: true, outcome });
    assert.ok(html.startsWith(`<article class="st-coach-proposal st-coach-proposal--docked"><div class="st-coach-proposal-head">${HEAD}</div>${LIST}`), outcome);
    return [outcome, html.slice(html.indexOf('</ul>') + 5)];
  }));
  const more = '<div class="st-coach-proposal-foot"><button type="button" class="st-coach-proposal-more" aria-expanded="false">and 1 more</button></div>';
  assert.deepEqual(said, {
    applied: `${more}<p class="st-coach-proposal-outcome">[circle-check]Applied</p></article>`,
    undone: `${more}<p class="st-coach-proposal-outcome">[undo2]Undone</p></article>`,
    rejected: `${more}<p class="st-coach-proposal-outcome">Rejected</p></article>`,
    stale: `${more}<p class="st-coach-proposal-outcome">The roadmap changed since. Nothing was applied.</p></article>`,
    replaced: `${more}<p class="st-coach-proposal-outcome">A newer suggestion replaced this one. Nothing was applied.</p></article>`,
  });
  assert.equal(card('three', { docked: true, outcome: 'applied' }).slice(card('three', { docked: true, outcome: 'applied' }).indexOf('</ul>') + 5),
    '<p class="st-coach-proposal-outcome">[circle-check]Applied</p></article>');
});

test('ProposalCard — pending on a roadmap the person only reads, it stands with its changes and no button', () => {
  const html = card('four', { docked: true, offered: false });
  assert.equal(html.slice(html.indexOf('</ul>') + 5), '<div class="st-coach-proposal-foot"><button type="button" class="st-coach-proposal-more" aria-expanded="false">and 1 more</button></div></article>');
  assert.ok(card('four', { offered: false }).startsWith(`<article class="st-coach-proposal"><div class="st-coach-proposal-head">${HEAD}</div>`), 'its head opens no review');
});

test('ChangeList — in the review a section is the step with what happens to it, its facts, a rewritten description and what it costs', () => {
  const { rows, review } = proposals.tidy;
  assert.equal(markup(React.createElement(ChangeList, { rows: [...rows, proposals.three.rows[2]], after: review.after })), [
    '<ul class="st-coach-changes">',
    '<li class="st-coach-change"><div class="st-coach-change-head"><span class="st-coach-change-symbol st-coach-change-symbol--accent" aria-hidden="true">[plus]</span><span class="st-coach-change-title">Sail with an instructor</span><span class="st-coach-change-subtitle">New step</span></div>',
    '<dl class="st-coach-change-facts"><div class="st-coach-change-fact"><dt>Kind</dt><dd>Build</dd></div><div class="st-coach-change-fact"><dt>Requires</dt><dd>Sail a triangle</dd></div></dl></li>',
    '<li class="st-coach-change"><div class="st-coach-change-head"><span class="st-coach-change-symbol st-coach-change-symbol--quiet" aria-hidden="true">[minus]</span><span class="st-coach-change-title">Tie a bowline</span><span class="st-coach-change-subtitle">Remove step</span></div>',
    '<dl class="st-coach-change-facts"><div class="st-coach-change-fact"><dt>Sail solo</dt><dd>Follows Name the boat parts and Sail a triangle</dd></div></dl>',
    '<p class="st-coach-change-footer">The roadmap would read 3 of 8 done.</p></li>',
    '<li class="st-coach-change"><div class="st-coach-change-head"><span class="st-coach-change-symbol st-coach-change-symbol--accent" aria-hidden="true">[pencil]</span><span class="st-coach-change-title">Rig the boat alone</span><span class="st-coach-change-subtitle">Renamed</span></div>',
    '<dl class="st-coach-change-facts"><div class="st-coach-change-fact"><dt>Was</dt><dd>Rig the boat</dd></div></dl></li>',
    '<li class="st-coach-change"><div class="st-coach-change-head"><span class="st-coach-change-symbol st-coach-change-symbol--accent" aria-hidden="true">[pencil]</span><span class="st-coach-change-title">Rig the boat</span><span class="st-coach-change-subtitle">Description rewritten</span></div>',
    '<p class="st-coach-change-described"><ins>Halyards, sheets, rudder, then the bung: a checklist.</ins></p></li>',
    '</ul>',
  ].join(''));
});

test('ChangeSymbol — each row of the shared words wears the symbol of what its line says first', () => {
  const symbols = Object.fromEntries(Contract.vectors('roadmap/coach/changes.json').filter((vector) => vector.input.row)
    .map((vector) => [vector.expect.line, /symbol--(\w+)" aria-hidden="true">\[([a-z0-9-]+)\]/.exec(markup(React.createElement(ChangeSymbol, { row: vector.input.row }))).slice(1).join(' ')]));
  assert.deepEqual(symbols, {
    'Add Sail with a coach': 'accent plus',
    'Sail with a friend follows the new step': 'accent link2',
    'Rewrite Tie a bowline’s description': 'accent pencil',
    'Remove Leave the dock': 'quiet minus',
    'Remove Tie a bowline': 'quiet minus',
    'Rename Tie a bowline to Tie a bowline in the dark': 'accent pencil',
    'Add the kind Drill': 'plain palette',
    'Merge Sail with a friend into Sail with someone': 'plain merge',
    'Split Tie a bowline into 2 steps': 'plain split',
    'Rename the kind Learn to Study': 'plain palette',
    'Change Sail with a friend’s links': 'accent pencil',
    'Rename Sail with a friend to Sail with crew': 'accent pencil',
    'Mark Tie a bowline done': 'accent check',
    'Merge Leave the dock into Sail with an instructor': 'plain merge',
    'Add Sail at night': 'accent plus',
    'Remove Sail with an instructor': 'quiet minus',
    'Sail with a friend no longer follows Leave the dock': 'quiet link2',
    'Sail with an instructor follows Sail with a friend': 'accent link2',
    'Sail solo follows both': 'accent link2',
    'Remove Rig the boat': 'quiet minus',
  });
});

const tree = new SkillTree({ id: TREE, title: 'Learn to sail', nodes: learnToSailNodes });
const previewOf = (name) => new ProposalPreview({ review: proposals[name].review, tree, completed: new Set(DONE), engine: new BubbleLayoutEngine() });
// What a drawing holds, by kind: its kept links lit and unlit, each disc's look, the marks' shapes and the names it writes.
function drawn(html) {
  const count = (pattern) => (html.match(pattern) ?? []).length;
  return {
    litLinks: count(/stroke="var\(--connector-active\)"/g), unlitLinks: count(/stroke="var\(--connector-inactive\)"/g),
    newLinks: count(/<path d="[^"]+" fill="none" stroke="var\(--color-brand\)" stroke-width="[\d.]+" stroke-dasharray/g),
    goneLinks: count(/stroke="var\(--text-tertiary\)"/g), minuses: count(/<circle[^>]+fill="var\(--text-tertiary\)"/g),
    faded: count(/<g opacity="0.3">/g), upNextRings: count(/stroke="var\(--color-brand-soft\)"/g), locked: count(/opacity="0.4"/g),
    newSteps: count(/fill="var\(--color-brand-soft\)"/g), badges: count(/<circle[^>]+fill="var\(--color-brand\)"/g),
    names: [...html.matchAll(/<text class="st-coach-diff-name st-coach-diff-name--(\w+)"[^>]*>(.*?)<\/text>/g)].map(([, look, lines]) => `${look}: ${lines.replace(/<\/tspan><tspan[^>]*>/g, ' / ').replace(/<[^>]+>/g, '')}`),
  };
}

test('DiffDrawing — small it is the picture with its marks and no names; at sheet size every step is named in its look', () => {
  const small = markup(React.createElement(DiffDrawing, { picture: previewOf('three').picture }));
  assert.ok(small.startsWith('<svg class="st-coach-diff" viewBox="'), small.slice(0, 80));
  assert.ok(small.includes('preserveAspectRatio="xMidYMid meet" aria-hidden="true">'));
  assert.deepEqual(drawn(small), { litLinks: 5, unlitLinks: 3, newLinks: 2, goneLinks: 1, minuses: 1, faded: 0, upNextRings: 2, locked: 3, newSteps: 1, badges: 1, names: [] });

  const sheet = markup(React.createElement(DiffDrawing, { picture: previewOf('tidy').picture, named: true, label: '3 suggested changes' }));
  assert.ok(sheet.startsWith('<div class="st-coach-diff-scroll" tabindex="0"><svg class="st-coach-diff" viewBox="'));
  assert.ok(sheet.includes('role="img" aria-label="3 suggested changes">'));
  assert.deepEqual(drawn(sheet), {
    litLinks: 4, unlitLinks: 3, newLinks: 2, goneLinks: 2, minuses: 2, faded: 1, upNextRings: 2, locked: 3, newSteps: 1, badges: 1,
    names: ['complete: Choose a sailing course', 'complete: Name the boat parts', 'complete: Rig the boat alone', 'removed: Tie a bowline', 'available: Read the wind',
      'locked: Leave the dock', 'locked: Sail a triangle', 'locked: Sail solo', 'added: Sail with an instructor'],
  });
});

const bar = (name, props = {}) => markup(React.createElement(ReviewBar, { rows: proposals[name].rows, after: proposals[name].review?.after ?? null, ...props }));
const BAR = '<div class="st-coach-review-bar" role="group" aria-label="Review"><button type="button" class="st-coach-review-exit" aria-label="Exit preview">[x]</button>';
const DECISION = '<button type="button" class="st-coach-button">Reject</button><button type="button" class="st-coach-button st-coach-button--fill">Apply</button>';

test('ReviewBar — it counts the changes previewed with Reject and Apply; where nothing folds or the proposal is decided it says why and offers neither', () => {
  assert.deepEqual({
    folds: bar('three'),
    one: bar('three', { rows: proposals.three.rows.slice(0, 1) }),
    outOfDate: bar('stale'),
    deleted: bar('stale', { deleted: [{ id: 'gone', label: 'Reef the sail', added: false }], outcome: 'stale' }),
    appliedElsewhere: bar('three', { outcome: 'applied' }),
    replaced: bar('three', { outcome: 'replaced' }),
  }, {
    folds: `${BAR}<p class="st-coach-review-line" role="status">Previewing 3 changes</p>${DECISION}</div>`,
    one: `${BAR}<p class="st-coach-review-line" role="status">Previewing 1 change</p>${DECISION}</div>`,
    outOfDate: `${BAR}<p class="st-coach-review-line" role="status">The roadmap changed since. Nothing was applied.</p></div>`,
    deleted: `${BAR}<p class="st-coach-review-line" role="status">Reef the sail was deleted after this suggestion. Ask Coach for a new one.</p></div>`,
    appliedElsewhere: `${BAR}<p class="st-coach-review-line" role="status">Applied</p></div>`,
    replaced: `${BAR}<p class="st-coach-review-line" role="status">A newer suggestion replaced this one. Nothing was applied.</p></div>`,
  });
});

test('ReviewBar — an Apply that wrote nothing says why with Apply still offered, and off where the roadmap is gone', async () => {
  const { AbilityCodes } = await import('../../../../../src/products/roadmap/domain/abilities/answers.js');
  assert.deepEqual({
    arriving: bar('three', { refused: AbilityCodes.roadmapUnavailable }),
    heldDelete: bar('stale', { refused: AbilityCodes.roadmapNotReady }),
    gone: bar('three', { refused: 'gone' }),
  }, {
    arriving: `${BAR}<p class="st-coach-review-line" role="status">Your roadmap is still arriving on this browser. Apply again in a moment.</p>${DECISION}</div>`,
    heldDelete: `${BAR}<p class="st-coach-review-line" role="status">There’s room for these changes once your delete is final. Apply again in a moment.</p>${DECISION}</div>`,
    gone: `${BAR}<p class="st-coach-review-line" role="status">The roadmap was deleted elsewhere. Nothing was applied.</p><button type="button" class="st-coach-button">Reject</button><button type="button" class="st-coach-button st-coach-button--fill" disabled="">Apply</button></div>`,
  });
});
