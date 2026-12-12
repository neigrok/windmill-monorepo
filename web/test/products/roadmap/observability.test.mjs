import test from 'node:test';
import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parse } from 'acorn';
import { transformWithEsbuild } from 'vite';

const web = fileURLToPath(new URL('../../../', import.meta.url));

function sourcePathsUnder(directory) {
  return readdirSync(join(web, directory), { withFileTypes: true }).flatMap((entry) => {
    const path = join(directory, entry.name);
    if (entry.isDirectory()) return sourcePathsUnder(path);
    return /\.jsx?$/.test(entry.name) ? [path] : [];
  });
}

function namesIn(text, pattern) {
  return [...new Set([...text.matchAll(pattern)].map((match) => match[1]))].sort();
}

const sources = sourcePathsUnder('src/products/roadmap').map((path) => ({ path, text: readFileSync(join(web, path), 'utf8') }));
const code = sources.map((source) => source.text).join('\n');
const doc = readFileSync(join(web, 'OBSERVABILITY.md'), 'utf8');
const roadmap = doc.slice(doc.indexOf('## Roadmap'));
const eventsTable = roadmap.slice(roadmap.indexOf('### Events'), roadmap.indexOf('### When an event stays silent'));
const failuresTable = roadmap.slice(roadmap.indexOf('### Technical failures'));
const documentedOperations = namesIn(failuresTable, /^\| `(roadmap-[a-z-]+)` \|/gm);

test('every event the roadmap emits has its row in OBSERVABILITY.md, and every row still has an emitter', () => {
  const inCode = [...new Set([
    ...namesIn(code, /\btrack\(\s*'([a-z_]+)'/g),
    ...namesIn(code, /name: '(roadmap_[a-z_]+)'/g),
    ...namesIn(code, /eventName = editing \? '([a-z_]+)'/g),
    ...namesIn(code, /eventName = editing \? '[a-z_]+' : '([a-z_]+)'/g),
  ])].sort();
  const documented = namesIn(eventsTable, /^\| [^|]+ \| `([a-z_]+)` \|/gm);
  assert.deepEqual(inCode, documented);
});

// One row of the events table: { door: { values: ['a', 'b'], optional: false } }, by event name.
function documentedRows() {
  const rows = new Map();
  for (const [, name, cell] of eventsTable.matchAll(/^\| [^|]+ \| `([a-z_]+)` \| (.+) \|$/gm)) {
    const row = {};
    for (const [, key, optional, values] of cell.matchAll(/`([a-zA-Z]+)(\?)?: ([^`]+)`/g)) {
      row[key] = { values: values.split('/'), optional: optional === '?' };
    }
    rows.set(name, [...(rows.get(name) ?? []), row]);
  }
  return rows;
}

function walk(node, visit) {
  if (!node || typeof node !== 'object') return;
  if (typeof node.type === 'string') visit(node);
  for (const child of Object.values(node)) {
    if (Array.isArray(child)) child.forEach((entry) => walk(entry, visit));
    else if (child && typeof child === 'object') walk(child, visit);
  }
}

const calleeName = (call) => call.callee.property?.name ?? call.callee.name;

// A property's literal values, or null when only the running code knows them.
function literalValues(value) {
  if (value.type === 'Literal') return [String(value.value)];
  if (value.type === 'ConditionalExpression') {
    const branches = [literalValues(value.consequent), literalValues(value.alternate)];
    return branches.every(Boolean) ? branches.flat() : null;
  }
  return null;
}

const COUNT_BUCKETS = ['0', '1', '2-5', '6-20', '21+'];
const CONTENT_MEMBERS = new Set(['label', 'title', 'name', 'email', 'description', 'text', 'note', 'message', 'body', 'prompt', 'answer', 'token', 'id']);
const CONTENT_VARIABLES = new Set(['label', 'title', 'email', 'description', 'text', 'note', 'message', 'body', 'prompt', 'answer', 'token']);
// The two ids an event may carry, each documented as a constant or an authored id.
const AUTHORED_IDS = { demo_open: 'treeId', birth: 'quest' };
const AUTHORED_QUEST_ID = '<authored quest id>';

function readsContent(value, event, key) {
  let found = false;
  walk(value, (node) => {
    if (node.type === 'Identifier' && CONTENT_VARIABLES.has(node.name)) found = true;
    if (node.type !== 'MemberExpression' || node.computed || !CONTENT_MEMBERS.has(node.property.name)) return;
    if (node.property.name !== 'id' || AUTHORED_IDS[event] !== key) found = true;
  });
  return found;
}

// What a props object holds: its keys, the spreads it folds in, and each value as written.
function propsOf(object, event) {
  const shape = { keys: new Map(), spreads: [], problems: [] };
  for (const property of object?.properties ?? []) {
    if (property.type === 'SpreadElement') {
      shape.spreads.push(property.argument.name);
      continue;
    }
    if (property.computed) {
      shape.problems.push(`${event}: a computed prop name`);
      continue;
    }
    const key = property.key.name ?? property.key.value;
    if (readsContent(property.value, event, key)) shape.problems.push(`${event}: ${key} reads content`);
    const bucketed = property.value.type === 'CallExpression' && calleeName(property.value) === 'countBucket';
    shape.keys.set(key, { values: bucketed ? COUNT_BUCKETS : literalValues(property.value), opaque: !bucketed && !literalValues(property.value), value: property.value });
  }
  return shape;
}

// A count that reaches a bucketed row around `countBucket`: the value is neither its call nor a name that holds one.
const isUnboundedCount = (value, buckets) => !buckets.has(value.type === 'MemberExpression' ? value.property.name : value.name);

// The names a source binds to a bucket: `const pending = countBucket(…)`.
function bucketNames(ast) {
  const names = new Set();
  walk(ast, (node) => {
    if (node.type === 'VariableDeclarator' && node.init?.type === 'CallExpression' && calleeName(node.init) === 'countBucket') names.add(node.id.name);
  });
  return names;
}

function fitsRow(shape, row, { partial, buckets }) {
  for (const [key, prop] of shape.keys) {
    if (!row[key]) return false;
    if (prop.values && !prop.values.every((value) => row[key].values.includes(value) || row[key].values[0] === AUTHORED_QUEST_ID)) return false;
    if (prop.opaque && row[key].values.includes('2-5') && isUnboundedCount(prop.value, buckets)) return false;
  }
  if (partial) return true;
  return Object.entries(row).every(([key, { optional }]) => optional || shape.keys.has(key));
}

// Functions that hand their last argument to a track call's spread, and the event it lands in.
const FORWARDERS = {
  'src/products/roadmap/graph/useGraphEditing.js': { writeEdit: { spread: 'changed', event: 'roadmap_board_edit' } },
  'src/products/roadmap/step/StepDetail.jsx': { act: { spread: 'extra', event: 'roadmap_board_step_action' } },
};

function readParsedEvents(parsedSources) {
  const found = { calls: [], problems: [] };
  for (const { path, ast } of parsedSources) {
    let eventNameChoices = null;
    walk(ast, (node) => {
      if (node.type === 'VariableDeclarator' && node.id.name === 'eventName') eventNameChoices = literalValues(node.init);
    });
    walk(ast, (node) => {
      if (node.type === 'ObjectExpression') {
        const name = node.properties.find((property) => property.key?.name === 'name');
        const props = node.properties.find((property) => property.key?.name === 'props');
        if (name?.value.type === 'Literal' && props?.value.type === 'ObjectExpression') found.calls.push({ path, ast, events: [name.value.value], props: props.value });
        return;
      }
      if (node.type !== 'CallExpression') return;
      const callee = calleeName(node);
      if (callee === 'track' || callee === 'trackEvent') {
        const [event, props] = node.arguments;
        const named = event?.type === 'MemberExpression' && event.property.name === 'name' && props?.type === 'MemberExpression' && props.property.name === 'props';
        if (named) return; // a descriptor, read above where it is written
        const events = event?.type === 'Identifier' && event.name === 'eventName' ? eventNameChoices : literalValues(event);
        if (!events) found.problems.push(`${path}: an event name that is not a literal`);
        else if (props && props.type !== 'ObjectExpression') found.problems.push(`${path}: ${events[0]} takes props that are not an object literal`);
        else found.calls.push({ path, ast, events, props });
      }
      const forwarder = FORWARDERS[path]?.[callee];
      const passed = node.arguments.at(-1);
      if (forwarder && node.arguments.length === 2) {
        if (passed.type === 'ObjectExpression') found.calls.push({ path, ast, events: [forwarder.event], props: passed, partial: true });
        else if (passed.type !== 'Identifier' || passed.name !== forwarder.spread) found.problems.push(`${path}: ${callee} takes props that are not an object literal`);
      }
    });
  }
  return found;
}

async function parseSource(path, text) {
  const { code: plain } = await transformWithEsbuild(text, path, { loader: 'jsx' });
  return { path, ast: parse(plain, { ecmaVersion: 'latest', sourceType: 'module' }) };
}

const parsedSources = Promise.all(sources.map(({ path, text }) => parseSource(path, text)));

// The events the sources emit, and every way one breaks the table: a prop or a value no row of its event takes, a spread
// no forwarder hands on, or content.
function auditEvents(parsed, rows) {
  const { calls, problems } = readParsedEvents(parsed);
  for (const { path, ast, events, props, partial } of calls) {
    const shape = propsOf(props, events[0]);
    const buckets = bucketNames(ast);
    problems.push(...shape.problems.map((problem) => `${path}: ${problem}`));
    for (const spread of shape.spreads) {
      if (!Object.values(FORWARDERS[path] ?? {}).some((forwarder) => forwarder.spread === spread)) problems.push(`${path}: ${events[0]} spreads ${spread}`);
    }
    // A composer's one call names two events, and only the running code knows which rows it can reach.
    const fits = events.some((event) => (rows.get(event) ?? []).some((row) => fitsRow(shape, row, { partial: partial || shape.spreads.length > 0, buckets })));
    if (!fits) problems.push(`${path}: ${events.join(' or ')} { ${[...shape.keys.keys()].join(', ')} } fits no row`);
  }
  return { calls, problems };
}

test('every prop of every event fits one row of its event in OBSERVABILITY.md, and none reads what someone wrote', async () => {
  const { calls, problems } = auditEvents(await parsedSources, documentedRows());
  assert.ok(calls.length > 150, `read ${calls.length} events`);
  assert.deepEqual(problems, []);
});

test('a tree attach’s step, outcome and target are read where the call writes them, so a value their row lacks fails the audit', async () => {
  const path = 'src/products/roadmap/board/useBoardActs.js';
  const { text } = sources.find((source) => source.path === path);
  const audit = async (written) => auditEvents([await parseSource(path, written)], documentedRows()).problems;
  const unfit = (...keys) => keys.map((each) => `${path}: roadmap_tree_attach { ${each} } fits no row`);
  const attach = 'step, band, view, place, mark, target, outcome';
  const landed = 'step, band, view, place, mark, target';
  const detach = 'step, band, view, place, mark, outcome';
  assert.deepEqual({
    written: await audit(text),
    step: await audit(text.replaceAll("'change' : 'attach'", "'change' : 'swap'")),
    outcome: await audit(text.replaceAll("'failed' : 'refused'", "'failed' : 'dropped'")),
    target: await audit(text.replaceAll("'subtree' : 'root'", "'subtree' : 'top'")),
  }, { written: [], step: unfit(attach, landed), outcome: unfit(attach, detach), target: unfit(attach, landed) });
});

// Four props take their value from running code, where the audit above cannot read them: each is held to one list.
test('the doors into a step’s tree, what an owner’s room knows of its trees, why a room cannot show its roadmap and why a birth planted nothing are the values OBSERVABILITY.md lists', async () => {
  const { TREE_DOORS } = await import('../../../src/products/roadmap/room/useTreeVisit.js');
  const { Opening, Openings } = await import('../../../src/products/roadmap/model/Opening.js');
  const { UNSHOWN } = await import('../../../src/products/roadmap/room/ReplicaReading.js');
  const { BirthFailure } = await import('../../../src/products/roadmap/room/ReplicaBirth.js');
  const rows = documentedRows();
  assert.deepEqual(rows.get('roadmap_tree_open').map((row) => row.door.values), [[...TREE_DOORS]]);
  const offered = namesIn(code, /\b(?:useTreeDoor|openTree)\([^()]*, '([a-z]+)'\)/g);
  assert.deepEqual(offered, [...TREE_DOORS].sort());

  const read = Opening.fromWire({ treeId: 't_sail', title: 'Sail', state: 'open', done: 1, total: 2, loop: false });
  const known = [[{}], [{ opening: read }], [{ opening: Opening.unread('t_sail') }]].map((steps) => Openings.known(steps));
  assert.deepEqual(rows.get('roadmap_view_open').map((row) => row.trees), [{ values: known, optional: true }]);

  assert.deepEqual(rows.get('roadmap_load').map((row) => row.outcome), [{ values: [...UNSHOWN], optional: false }]);
  const unshown = namesIn(code, /\bunshown\('([a-z]+)'\)/g).concat(namesIn(code, /\{ unshown: '([a-z]+)' \}/g));
  assert.deepEqual(unshown.sort(), [...UNSHOWN].sort());

  const plantedNothing = BirthFailure.REASONS.filter((reason) => reason !== 'marks');
  assert.deepEqual(rows.get('roadmap_board_create').filter((row) => row.reason).map((row) => row.reason), [{ values: plantedNothing, optional: true }]);
  assert.match(failuresTable, new RegExp(`^\\| \`roadmap-plant\` \\|[^\\n]*\`reason: ${BirthFailure.REPORTED.join('/')}\``, 'm'));
});

// Each function a roadmap source reports through, by where its operation stands among its arguments.
const REPORTERS = new Map([['reportRoadmapFailure', 0], ['reportUnexpectedFailure', 0], ['report', 0], ['reportFailure', 0],
  ['reportExportFailure', 0], ['writeFailure', 0], ['capture', 1], ['captureError', 1]]);
const OPERATION = /^roadmap-[a-z]+(?:-[a-z]+)*$/;

// The operations a static operation names: a literal, none at all, or the name `operation` standing for one written
// literally where it is given; null for an operation only the running code knows.
function operationNames(node) {
  if (node.type === 'Literal') {
    if (node.value === null) return [];
    return OPERATION.test(String(node.value)) ? [node.value] : null;
  }
  if (node.type === 'Identifier') return node.name === 'operation' ? [] : null;
  if (node.type === 'MemberExpression') return node.property.name === 'operation' ? [] : null;
  const branches = node.type === 'LogicalExpression' ? [node.left, node.right] : node.type === 'ConditionalExpression' ? [node.consequent, node.alternate] : null;
  const names = branches?.map(operationNames);
  return names?.every(Boolean) ? names.flat() : null;
}

// What a source reports to Sentry: each operation a reporter is handed, or an `operation` is given that one is later
// handed, and each report that names no static operation or builds its message at run time. A name spelled anywhere
// else, a mark or a refusal code, is no operation.
function readReports(path, ast) {
  const found = { operations: new Set(), problems: [] };
  const named = (operation) => {
    const names = operationNames(operation);
    if (names) names.forEach((name) => found.operations.add(name));
    else found.problems.push(`${path}: an operation that is not a literal`);
  };
  walk(ast, (node) => {
    const given = [
      node.type === 'Property' && !node.computed && node.key.name === 'operation' && node.value.type !== 'AssignmentPattern' && node.value,
      node.type === 'AssignmentPattern' && node.left.name === 'operation' && node.right,
      node.type === 'VariableDeclarator' && node.id.name === 'operation' && node.init,
    ].find(Boolean);
    if (given) named(given);
    if (node.type !== 'CallExpression' || !REPORTERS.has(calleeName(node))) return;
    const at = REPORTERS.get(calleeName(node));
    const [operation, error] = node.arguments.slice(at);
    if (!operation || operation.type === 'SpreadElement') return;
    named(operation);
    const built = error?.type === 'NewExpression' ? error.arguments[0] : null;
    if (built && built.type !== 'Literal') found.problems.push(`${path}: a report whose error message is built at run time`);
  });
  return found;
}

test('every Sentry operation the roadmap reports has its row in OBSERVABILITY.md, and every row still reports', async () => {
  const reported = (await parsedSources).flatMap(({ path, ast }) => [...readReports(path, ast).operations]);
  assert.deepEqual([...new Set(reported)].sort(), documentedOperations);
});

test('an operation is what a report is handed: a roadmap-* name elsewhere is none, and a report of a name the table lacks is one', () => {
  const documented = new Set(documentedOperations);
  const read = (path, text) => readReports(path, parse(text, { ecmaVersion: 'latest', sourceType: 'module' }));
  const elsewhere = read('mark.js', "const MARK = 'roadmap-x'; performance.mark(MARK); reportRoadmapFailure('roadmap-load', error);");
  const unlisted = read('report.js', "this.report('roadmap-x', error); capture('issue', 'roadmap-y', [], '/app/roadmap');");
  assert.deepEqual({ elsewhere: [...elsewhere.operations], unlisted: [...unlisted.operations] }, { elsewhere: ['roadmap-load'], unlisted: ['roadmap-x', 'roadmap-y'] });
  assert.deepEqual({ elsewhere: documented.has('roadmap-load'), unlisted: [...unlisted.operations].filter((name) => documented.has(name)) },
    { elsewhere: true, unlisted: [] });
});

test('every Sentry report names a static operation and builds no message from what someone wrote', async () => {
  const problems = (await parsedSources).flatMap(({ path, ast }) => readReports(path, ast).problems);
  assert.deepEqual(problems, []);
});
