#!/usr/bin/env python3
import json
import re
import sys
from pathlib import Path

# Roadmap Coach's contract (docs/foundation/roadmap-coach.md): the catalog, its vectors and its caps, each held to the
# tables of the spec and to the sources it names.
ROOT = Path(__file__).parent
REPO = ROOT.parents[2]
SPEC = 'docs/foundation/roadmap-coach.md'
VERSION = 'roadmap/1'
ENTRY = {'name', 'description', 'input', 'result', 'class', 'agent', 'seats', 'strict', 'phrase', 'ui'}
CLASSES = {'read', 'add', 'change', 'remove'}
AGENTS = {'runs', 'proposes', 'drafts', 'withheld'}
SEATS = {'any', 'bound'}
RESULT_BYTES = 16 * 1024
# What the kit's schema checks read (domain-kit.md §9.4) and strict mode accepts (gym-coach-on-ai-service.md §3).
KEYWORDS = {'type', 'description', 'properties', 'required', 'additionalProperties', 'items', 'enum', 'const', 'minItems', 'pattern'}
TYPES = {'object', 'array', 'string', 'integer', 'number', 'boolean', 'null'}
# A pattern keeps to explicit classes, which Swift, Kotlin, JavaScript and strict mode all read alike.
QUANTIFIER = re.compile(r'(?<!\\)\{(\d+)(,(\d*))?\}')
QUANTIFIER_RANGE = 64
REF = re.compile(r'^new:[a-z0-9][a-z0-9-]{0,31}$')
CURSOR = re.compile(r'^(0|[1-9][0-9]{0,8})\.[1-9][0-9]{0,8}\.[0-9a-f]{16}$')
# The fields a later part of a paged object carries beside what names it, a step's or a row's `id` or a guide's `treeId` or
# `folderId` (§5.2).
LONG = {'description', 'links', 'prerequisites', 'subtasks', 'text', 'frontier'}
# The counts of a roadmap's steps, or of one kind's: how many, and how many stand in each state (§5.1).
COUNTS = ['total', 'done', 'available', 'locked', 'unknown']
# A cap's unit in limits.json, and the unit the registry and the web state it in.
UNITS = {'characters': 'chars', 'bytes': 'bytes', 'items': None}
WEB_SPECS = re.compile(r'export const RoadmapSpecs = Object\.freeze\(\{(.*?)\n\}\);', re.S)
WEB_SPEC = re.compile(r"(\w+):\s*(chars|new CountSpec)\(\s*'([^']*)',\s*(?:(\d+)|\{([^}]*)\})")
# A normalized tree as the domain's pure reads take it, every field spelled (abilities/README.md).
TREE = {'id', 'present', 'read', 'own', 'updatedAt', 'parent', 'meta', 'nodes', 'edges', 'kinds', 'marks', 'pointers'}
FOLDER = {'id', 'present', 'born', 'name', 'guide'}
NODE = ({'id', 'present', 'born', 'rc', 'ru', 'label', 'icon', 'color', 'ord', 'status', 'description', 'links', 'branch'}, {'branchStamp'})
EDGE = ({'from', 'to', 'present'}, set())
KIND = ({'id', 'present', 'born', 'hue', 'label', 'description', 'ord'}, set())
MARK = ({'node', 'status', 'outOfOrder', 'recordedAt', 'deviceAt'}, {'stamp'})
POINTER = ({'node', 'present', 'opens'}, {'setAt'})
# The stamps of one record's registers, as the standing roadmap carries them, the copy's and the turn's alike.
STAMPS = {'scope', 't', 'id', 'life', 'f'}
# A register of a proposal's base (§7), and the types of record it may name.
BASE = {'t', 'id', 'register', 'stamp'}
BASE_TYPES = {'node', 'edge', 'kind', 'progress'}
# The New step form's draft a `draft_step` case gives and expects (§6.2), and the fields a call fills, in the form's order.
DRAFT = {'step', 'label', 'description', 'color', 'requires', 'opens', 'links'}
DRAFT_FIELDS = ['label', 'description', 'kind', 'requires', 'opens', 'links']
# The fields of the roadmap a proposal leaves, as `folded` pins it, each kind and each step.
FOLDED_KIND = {'id', 'label', 'hue', 'description'}
FOLDED_STEP = {'id', 'label', 'color', 'description', 'links', 'prerequisites', 'state'}
# The fields of a change that name a step or a kind, a ref among them.
NAMES = ('nodeId', 'prerequisiteId', 'removeId', 'kind')
# The codes that refuse a whole call, before any change of a proposal folds (§7).
CALL_CODES = {'not-owner', 'roadmap-unavailable', 'unknown-roadmap'}
# The codes §6 refuses a write with before its caps: the roadmap and whether the write may reach it (rules 1 to 3), and
# the rules of its input; and a draft's form gone (§6.2).
BEFORE_CAPS = CALL_CODES | {'invalid-input', 'roadmap-not-ready', 'out-of-scope', 'no-draft'}
# A text the domain cannot store: one that holds U+0000 or a lone surrogate (§6.1, `invalid-input`).
UNSTORABLE = re.compile('[\x00\ud800-\udfff]')
# The white space the domain trims from either end of an address before it measures it, ECMAScript's `trim`, which
# Python's `strip` reads otherwise.
TRIM = '\t\n\v\f\r \u00a0\u1680\u2000\u2001\u2002\u2003\u2004\u2005\u2006\u2007\u2008\u2009\u200a\u2028\u2029\u202f\u205f\u3000\ufeff'
# What a read saw (§5): its cases' file, each a read ability's call, and the stamps the copy holds of what it answered.
SEEN = 'abilities/seen.json'
# The setting of a conversation (D-8): its cases' file.
SETTING = 'abilities/setting.json'
# The titles of its frontier a row of list_trees gives (§5.1).
FRONTIER_TITLES = 10

def refuse(where, reason):
    raise ValueError(f'{where}: {reason}')

def members(value, required, where, optional=frozenset()):
    if not isinstance(value, dict): refuse(where, 'not an object')
    missing = sorted(set(required) - set(value))
    if missing: refuse(where, f'no `{missing[0]}`')
    extra = sorted(set(value) - set(required) - set(optional))
    if extra: refuse(where, f'`{extra[0]}` is not one of its keys')

def scalar(value):
    return value is None or isinstance(value, (str, bool, int, float))

def ticked(cell):
    return re.findall(r'`([^`]+)`', cell)

# The spec's tables the contract is held to: §4's abilities, §5.1's fields, §6's actions and caps, §6.1's codes and
# §7's ops.
class Spec:
    def __init__(self, text):
        self.abilities = {ticked(row[0])[0]: (row[1], row[2]) for row in self.table(text, '## §4 The catalog')}
        fields = self.table(text, '### §5.1 What each read answers')
        self.fields = [ticked(row[0])[0] for row in fields]
        self.states = next(ticked(row[1]) for row in fields if ticked(row[0]) == ['state'])
        self.actions = {ticked(row[0])[0]: ({name for name in ticked(row[1]) if name[0].isupper()}, set(re.findall(r'\w+', row[2]))) for row in self.table(text, '## §6 Writing')}
        self.caps = {ticked(row[0])[0]: {'max': int(row[1]), 'unit': row[2], 'registry': ticked(row[3]), 'web': (ticked(row[4]) or [None])[0]}
                     for row in self.table(text, '## §6 Writing', 1)}
        self.codes = {ticked(row[0])[0] for row in self.table(text, '### §6.1 Refusals')}
        self.ops = {ticked(row[0])[0]: (ticked(row[1]), ticked(row[2])) for row in self.table(text, '## §7 Proposals')}

    @staticmethod
    def table(text, heading, skip=0):
        if heading not in text: refuse(SPEC, f'no `{heading}`')
        rows, tables, inside = [], [], False
        for line in text[text.index(heading) + len(heading):].split('\n'):
            if line.startswith('#'): break
            line = line.strip()
            if line.startswith('|'):
                cells = [cell.strip() for cell in line.strip('|').split('|')]
                if not inside: inside = True; rows = []
                elif not set(''.join(cells)) <= {'-', ':', ' '}: rows.append(cells)
            elif inside:
                inside = False
                tables.append(rows)
        if inside: tables.append(rows)
        if len(tables) <= skip: refuse(SPEC, f'no table {skip + 1} under `{heading}`')
        return tables[skip]

def check_pattern(pattern, where):
    try: re.compile(pattern)
    except re.error: refuse(where, f'an unknown pattern, `{pattern}`, which does not compile')
    in_class = False
    index = 0
    while index < len(pattern):
        char = pattern[index]
        if char == '\\':
            escaped = pattern[index + 1:index + 2]
            if escaped.isalnum(): refuse(where, f'an unknown pattern, `{pattern}`: `\\{escaped}`, where the vocabulary escapes punctuation alone')
            index += 2
            continue
        if in_class: in_class = char != ']'
        elif char == '[': in_class = True
        elif char == '.': refuse(where, f'an unknown pattern, `{pattern}`: `.`, where the vocabulary writes each class out')
        elif char == '(' and pattern[index + 1:index + 2] == '?' and pattern[index + 2:index + 3] != ':': refuse(where, f'an unknown pattern, `{pattern}`: a `(?` group other than `(?:`')
        index += 1
    for low, comma, high in QUANTIFIER.findall(pattern):
        if comma and not high or int(high or low) > QUANTIFIER_RANGE: refuse(where, f'an unknown pattern, `{pattern}`: a quantifier range past {QUANTIFIER_RANGE}')

def check_schema(schema, where):
    if not isinstance(schema, dict): refuse(where, 'no schema')
    unknown = sorted(set(schema) - KEYWORDS)
    if unknown: refuse(where, f'`{unknown[0]}` is not in the shared vocabulary')
    kinds = schema['type'] if isinstance(schema.get('type'), list) else [schema.get('type')]
    if not kinds or not all(kind in TYPES for kind in kinds): refuse(where, 'a schema without a known `type`')
    if 'object' in kinds:
        if schema.get('additionalProperties') is not False: refuse(where, 'an object without `additionalProperties: false`')
        if not isinstance(schema.get('required'), list): refuse(where, 'an object without `required`')
        properties = schema.get('properties', {})
        for name in schema['required']:
            if name not in properties: refuse(where, f'`{name}` required but not a property')
        for name, child in properties.items(): check_schema(child, f'{where}.{name}')
    elif 'properties' in schema or 'required' in schema or 'additionalProperties' in schema: refuse(where, 'an object\'s keywords on a schema that is not `type: object`')
    if 'array' in kinds:
        if 'items' not in schema: refuse(where, 'an array without `items`')
        check_schema(schema['items'], f'{where}[]')
    if 'minItems' in schema and (type(schema['minItems']) is not int or schema['minItems'] not in (0, 1)): refuse(where, '`minItems` other than the integer 0 or 1')
    if 'enum' in schema and not (isinstance(schema['enum'], list) and schema['enum'] and all(scalar(item) for item in schema['enum'])): refuse(where, '`enum` that is not a list of scalars')
    if 'const' in schema and not scalar(schema['const']): refuse(where, '`const` that is not a scalar')
    if 'pattern' in schema:
        if not isinstance(schema['pattern'], str): refuse(where, '`pattern` that is not a string')
        check_pattern(schema['pattern'], where)

# What a result schema says beside its `maxBytes`, or None where it says nothing more.
def result_schema(ability):
    shape = {key: value for key, value in ability['result'].items() if key != 'maxBytes'}
    return shape or None

# A value against a schema of the shared vocabulary, as the gate's Shape rule holds a call to it.
def fault(value, schema, where):
    def matches(kind):
        if kind == 'integer': return type(value) is int or type(value) is float and value.is_integer()
        if kind == 'number': return type(value) in (int, float)
        return {'object': dict, 'array': list, 'string': str, 'boolean': bool, 'null': type(None)}[kind] is type(value)
    kinds = schema['type'] if isinstance(schema['type'], list) else [schema['type']]
    if not any(matches(kind) for kind in kinds): return f'{where}: not {schema["type"]}'
    if 'enum' in schema and value not in schema['enum']: return f'{where}: not one of the enum'
    if 'const' in schema and value != schema['const']: return f'{where}: not the constant'
    if isinstance(value, dict):
        properties = schema.get('properties', {})
        for name in schema.get('required', []):
            if name not in value: return f'{where}.{name}: required'
        for name, member in value.items():
            if name not in properties: return f'{where}.{name}: not a property'
            found = fault(member, properties[name], f'{where}.{name}')
            if found: return found
    if isinstance(value, list):
        if len(value) < schema.get('minItems', 0): return f'{where}: fewer than {schema["minItems"]} items'
        for index, item in enumerate(value):
            found = fault(item, schema['items'], f'{where}[{index}]')
            if found: return found
    if isinstance(value, str) and 'pattern' in schema and not re.fullmatch(schema['pattern'], value): return f'{where}: not {schema["pattern"]}'
    return None

# The canonical text a page is measured on (abilities/README.md): JCS, for the integers, ASCII keys and text it holds.
def canonical(value, where):
    def walk(item):
        if type(item) is float: refuse(where, 'a number with a fraction, which no roadmap answer holds')
        if isinstance(item, dict):
            for key, member in item.items():
                if not key.isascii(): refuse(where, f'a key past ASCII, `{key}`')
                walk(member)
        if isinstance(item, list):
            for member in item: walk(member)
    walk(value)
    try: return json.dumps(value, ensure_ascii=False, separators=(',', ':'), sort_keys=True).encode()
    except UnicodeEncodeError: refuse(where, 'a lone surrogate, which no canonical text holds')

# A page keeps §5.2's rules a reader can see: its cursor's form, and parts that start a page and fill one alone.
def check_page(page, where):
    if 'nextCursor' in page and not CURSOR.match(page['nextCursor']): refuse(where, f'a `nextCursor`, `{page["nextCursor"]}`, that is not index.part.digest')
    objects = ([page['tree']] if 'tree' in page else []) + page.get('guides', []) + page.get('steps', []) + page.get('trees', [])
    for index, item in enumerate(objects):
        if 'part' not in item and 'parts' not in item: continue
        part, parts = item.get('part'), item.get('parts')
        if type(part) is not int or type(parts) is not int or not 1 <= part <= parts or parts < 2: refuse(where, 'a part that is not `part` n of `parts` N, N at least 2')
        if index != 0: refuse(where, 'an object in parts that does not start its page')
        if part < parts and (len(objects) != 1 or 'nextCursor' not in page): refuse(where, 'a part before the last that does not take its page alone')
        extra = sorted(set(item) - {'id', 'treeId', 'folderId', 'part', 'parts'} - LONG)
        if part > 1 and extra: refuse(where, f'a later part that carries `{extra[0]}`')

# Whether a part's piece of a text or a list can be that part of the whole: its start, its end, or a run within it.
def within(piece, whole, part, parts):
    if part == 1: return whole[:len(piece)] == piece
    if part == parts: return len(piece) <= len(whole) and whole[len(whole) - len(piece):] == piece
    return any(whole[start:start + len(piece)] == piece for start in range(len(whole) - len(piece) + 1))

# A step's checklist as the case gives it: the subtasks of `step` in roadmap `tree`, `{label, done}`, in order.
def checklist_of(given, tree, step):
    return [{'label': each['label'], 'done': each['done']} for each in given.get('subtasks', []) if each['tree'] == tree and each['step'] == step]

# What a read answers of a step, held to the step the case gives, where a field is the step's own value (§5.1).
def check_projection(item, node, checklist, where):
    for field, held in [('description', node['description']), ('links', node['links']), ('subtasks', checklist)]:
        if field not in item: continue
        if 'part' not in item and item[field] != held: refuse(where, f'`{item["id"]}`\'s {field}, which is not the step\'s')
        if 'part' in item and not within(item[field], held, item['part'], item['parts']): refuse(where, f'`{item["id"]}`\'s {field} in part {item["part"]}, which is not that part of the step\'s')
    if 'label' in item and item['label'] != node['label']: refuse(where, f'`{item["id"]}`\'s label, which is not the step\'s')
    if 'summary' in item and item['summary'] != (node['description'][:160] + '…' if len(node['description']) > 160 else node['description']): refuse(where, f'`{item["id"]}`\'s summary, which is not its description cut after 160 characters')

# A text as `find_nodes` reads it (§5.1): in upper case and then in lower case, each letter by its own mapping alone.
def folded(text):
    return ''.join(letter.lower() for letter in text.upper())

# What `find_nodes` answers of a text (§5.1): each step found holds it in its id, label or description, in either case of
# every letter, and where the text is all the call asks, and the answer whole, it leaves out no step that does.
def check_found(page, tree, input, where):
    if 'query' not in input: return
    holding = {node['id'] for node in tree['nodes'] if node['present'] and any(folded(input['query']) in folded(node[field]) for field in ('id', 'label', 'description'))}
    found = {step['id'] for step in page['steps']}
    if found - holding: refuse(where, f'a step `{min(found - holding)}` that does not hold the text')
    if holding - found and not set(input) - {'treeId', 'query', 'fields'} and 'nextCursor' not in page: refuse(where, f'no step `{min(holding - found)}`, which holds the text')

# The room's actions, and the inputs the domain corpus gives each: the keys every case holds, and every key one holds.
class Actions:
    def __init__(self, directory):
        self.shapes = {}
        for path in sorted(directory.glob('*-actions.json')):
            for case in json.loads(path.read_text()):
                if 'action' not in case['input']: continue
                keys = set(case['input']['input'])
                required, allowed = self.shapes.get(case['input']['action'], (keys, set()))
                self.shapes[case['input']['action']] = (required & keys, allowed | keys)

class Contract:
    def __init__(self, catalog, spec, limits, registry, rules, files, actions, seen, setting):
        self.catalog, self.spec, self.limits, self.registry, self.rules, self.files, self.actions = catalog, spec, limits, registry, rules, files, actions
        self.seen, self.setting = seen, setting

    @staticmethod
    def read():
        limits = json.loads((ROOT / 'limits.json').read_text())
        return Contract(json.loads((ROOT / 'catalog.json').read_text()), Spec((REPO / SPEC).read_text()), limits,
                        json.loads((REPO / limits['registry']).read_text()), (REPO / limits['web']).read_text(),
                        {path.stem: json.loads(path.read_text()) for path in (ROOT / 'abilities').glob('*.json') if path.name not in (Path(SEEN).name, Path(SETTING).name)},
                        Actions(ROOT / 'domain'), json.loads((ROOT / SEEN).read_text()), json.loads((ROOT / SETTING).read_text()))

    def check(self):
        self.check_catalog()
        self.check_limits()
        return self.check_vectors() + self.check_seen() + self.check_setting()

    def ability(self, name):
        return next(ability for ability in self.catalog['abilities'] if ability['name'] == name)

    # --- the catalog
    def check_catalog(self):
        catalog, spec = self.catalog, self.spec
        members(catalog, {'catalog', 'abilities'}, 'the catalog')
        if catalog['catalog'] != VERSION: refuse('the catalog', f'`{catalog["catalog"]}` where it is `{VERSION}`')
        if not isinstance(catalog['abilities'], list): refuse('the catalog', '`abilities` that is not a list')
        names = []
        for ability in catalog['abilities']:
            where = ability.get('name') if isinstance(ability, dict) and isinstance(ability.get('name'), str) else 'an ability'
            if not isinstance(ability, dict) or 'input' not in ability: refuse(where, 'no input schema')
            members(ability, ENTRY, where)
            if where in names: refuse(where, 'named twice')
            names.append(where)
            for text in ['description', 'phrase', 'ui']:
                if not isinstance(ability[text], str) or not ability[text]: refuse(where, f'`{text}` that is not words')
            for key, words in [('class', CLASSES), ('agent', AGENTS), ('seats', SEATS)]:
                if ability[key] not in words: refuse(where, f'`{key}: {ability[key]}` is not one of {sorted(words)}')
            if type(ability['strict']) is not bool: refuse(where, '`strict` that is not a boolean')
            if ability['agent'] == 'runs' and ability['class'] == 'remove': refuse(where, 'an ability that runs at once and removes; a removal is a change of a proposal (§4)')
            if (ability['class'], ability['agent']) != spec.abilities.get(where, (ability['class'], ability['agent'])): refuse(where, f'`{ability["class"]}` and `{ability["agent"]}`, where §4 has `{spec.abilities[where][0]}` and `{spec.abilities[where][1]}`')
            if ability['seats'] != 'any' or ability['strict'] is not False: refuse(where, 'seats other than `any` or a strict tool, where §4 offers every ability signed out and none strict')
            if not isinstance(ability['input'], dict) or ability['input'].get('type') != 'object': refuse(where, 'an input schema that is not `type: object`')
            check_schema(ability['input'], where)
            if not isinstance(ability['result'], dict): refuse(where, 'a result schema that is not an object')
            bound = ability['result'].get('maxBytes')
            if ability['class'] == 'read' and bound != RESULT_BYTES: refuse(where, f'a read whose result is not held to {RESULT_BYTES} bytes (§5)')
            if ability['class'] != 'read' and bound is not None: refuse(where, 'a `maxBytes` on an answer that is no read\'s')
            if result_schema(ability) is None: refuse(where, 'an answer with no schema, where §4 states every ability\'s')
            check_schema(result_schema(ability), f'{where} → result')
        if sorted(names) != sorted(spec.abilities): refuse('the catalog', f'abilities {sorted(set(names) ^ set(spec.abilities))} in one of the catalog and §4 alone')
        self.check_reads()
        self.check_writes()
        self.check_ops()
        hues = next(entry for entry in self.registry['types'] if entry['type'] == 'kind')['fields']['hue']['domain']['enum']
        colors = next(entry for entry in self.registry['types'] if entry['type'] == 'node')['fields']['color']['domain']['enum']
        if colors != hues: refuse(self.limits['registry'], f'step colours {colors}, where its kinds\' hues are {hues}')
        for where, schema in [('propose_roadmap_change.changes[].hue', self.change_schema()['properties']['hue']), ('get_tree → result.tree.kinds[].hue', self.ability('get_tree')['result']['properties']['tree']['properties']['kinds']['items']['properties']['hue'])]:
            if schema['enum'] != hues: refuse(where, f'hues {schema["enum"]}, where the registry has {hues}')

    def check_reads(self):
        for ability in self.catalog['abilities']:
            if ability['class'] != 'read': continue
            if ability['input']['properties'].get('cursor') != {'type': 'string'}: refuse(ability['name'], 'a `cursor` other than a string alone, whose form the read checks and whose use the prompt states once (§5.2)')
        for name in ['get_tree', 'get_nodes', 'find_nodes']:
            ability = self.ability(name)
            if ability['input']['properties']['fields']['items']['enum'] != self.spec.fields: refuse(name, f'`fields` other than §5.1\'s, {self.spec.fields}')
            step = ability['result']['properties']['steps']['items']
            if sorted(set(step['properties']) - {'part', 'parts'}) != sorted(self.spec.fields): refuse(name, 'an answered step whose fields are not §5.1\'s')
            if step['properties']['state']['enum'] != self.spec.states: refuse(name, f'states other than §5.1\'s, {self.spec.states}')

    def check_writes(self):
        for name, (actions, answer) in self.spec.actions.items():
            ability = self.ability(name)
            if sorted(ability['result']['properties']) != sorted(answer): refuse(name, f'an answer of {sorted(ability["result"]["properties"])}, where §6 answers {sorted(answer)}')
        writes = sorted(ability['name'] for ability in self.catalog['abilities'] if ability['agent'] == 'runs' and ability['class'] != 'read')
        if writes != sorted(self.spec.actions): refuse('the catalog', f'direct writes {writes}, where §6 names the actions of {sorted(self.spec.actions)}')

    def change_schema(self):
        return self.ability('propose_roadmap_change')['input']['properties']['changes']['items']

    def check_ops(self):
        propose, change = self.ability('propose_roadmap_change'), self.change_schema()
        if change['properties']['op']['enum'] != list(self.spec.ops): refuse('propose_roadmap_change', f'ops other than §7\'s, {list(self.spec.ops)}')
        named = sorted({field for required, optional in self.spec.ops.values() for field in required + optional} | {'op'})
        if sorted(change['properties']) != named: refuse('propose_roadmap_change', f'change fields {sorted(change["properties"])}, where §7 names {named}')
        if propose['input']['properties']['changes'].get('minItems') != 1: refuse('propose_roadmap_change', '`changes` without `minItems: 1`, where §7 takes one to 100')
        for ref in [change['properties']['ref'], change['properties']['parts']['items']['properties']['ref']]:
            if ref.get('pattern') != REF.pattern: refuse('propose_roadmap_change', f'a `ref` whose pattern is not §7\'s, `{REF.pattern}`')
        lines = {}
        for line in propose['description'].split('\n'):
            found = re.match(r'^([a-z_]+): ([^.]+)\.', line)
            if not found: continue
            fields = found[2].split(', ')
            lines[found[1]] = ([field for field in fields if not field.endswith('?')], [field[:-1] for field in fields if field.endswith('?')])
        for op, (required, optional) in self.spec.ops.items():
            if op not in lines: refuse('propose_roadmap_change', f'no line `{op}: …` of its fields in the description')
            if lines[op] != (required, optional): refuse('propose_roadmap_change', f'the line of `{op}` says required {lines[op][0]}, optional {lines[op][1]}, where §7 has {required} and {optional}')
        extra = sorted(set(lines) - set(self.spec.ops))
        if extra: refuse('propose_roadmap_change', f'a line for `{extra[0]}`, which is no op of §7')

    # --- the caps
    def check_limits(self):
        limits, spec = self.limits, self.spec
        members(limits, {'registry', 'web', 'limits'}, 'limits.json')
        if sorted(limits['limits']) != sorted(spec.caps): refuse('limits.json', f'caps {sorted(set(limits["limits"]) ^ set(spec.caps))} in one of limits.json and §6 alone')
        block = WEB_SPECS.search(self.rules)
        if block is None: refuse(limits['web'], 'no `RoadmapSpecs`')
        specs = {}
        for name, kind, path, chars, braces in WEB_SPEC.findall(block[1]):
            if name in specs: refuse(limits['web'], f'`RoadmapSpecs.{name}` defined twice')
            count = re.search(r'max:\s*(\d+)', braces or '')
            specs[name] = (path, 'chars' if kind == 'chars' else None, int(chars) if chars else int(count[1]) if count else None)
        for name, limit in limits['limits'].items():
            members(limit, {'max', 'unit', 'registry'}, name, {'web'})
            stated = {'max': limit['max'], 'unit': limit['unit'], 'registry': limit['registry'], 'web': limit.get('web')}
            if stated != spec.caps[name]: refuse(name, f'{stated} here, where §6 has {spec.caps[name]}')
            if type(limit['max']) is not int or limit['max'] < 1: refuse(name, '`max` that is not a positive integer')
            if limit['unit'] not in UNITS: refuse(name, f'`unit: {limit["unit"]}` is not one of {sorted(UNITS)}')
            for reference in limit['registry']:
                declared = self.registry_cap(reference, limit['unit'])
                if declared is None: refuse(name, f'`{reference}` declares no cap in {limits["registry"]}')
                if declared[1] != UNITS[limit['unit']]: refuse(name, f'{limit["unit"]} here, {declared[1]} in the registry\'s {reference}')
                if declared[0] != limit['max']: refuse(name, f'{limit["max"]} here, {declared[0]} in the registry\'s {reference}')
            if 'web' not in limit: continue
            if limit['web'] not in specs: refuse(name, f'`{limit["web"]}` is no spec of {limits["web"]}')
            path, unit, value = specs[limit['web']]
            if path != limit['registry'][0]: refuse(name, f'the web\'s RoadmapSpecs.{limit["web"]} holds `{path}`, where the registry\'s is `{limit["registry"][0]}`')
            if unit != UNITS[limit['unit']]: refuse(name, f'{limit["unit"]} here, {unit or "items"} in the web\'s RoadmapSpecs.{limit["web"]}')
            if value != limit['max']: refuse(name, f'{limit["max"]} here, {value} in the web\'s RoadmapSpecs.{limit["web"]}')

    # The cap a registry path declares, and the unit it counts in: a type's count, an id's length, a field's length or
    # items, or the length of a property of a field's items.
    def registry_cap(self, reference, unit):
        type_name, *path = reference.split('.')
        entry = next((entry for entry in self.registry['types'] if entry['type'] == type_name), None)
        if entry is None: return None
        if not path: return None if entry.get('cap') is None else (entry['cap'], None)
        if path == ['id']: return None if 'idDomain' not in entry else (entry['idDomain'].get('max'), entry['idDomain'].get('unit'))
        field = entry['fields'].get(path[0], {})
        if len(path) == 2: field = field.get('domain', {}).get('items', {}).get('properties', {}).get(path[1], {})
        if unit == 'items': return None if 'maxItems' not in field.get('domain', {}) else (field['domain']['maxItems'], None)
        return None if 'max' not in field else (field['max'], field.get('unit'))

    # --- the vectors
    def check_vectors(self):
        cases = 0
        for name, file in sorted(self.files.items()):
            if name not in [ability['name'] for ability in self.catalog['abilities']]: refuse(f'abilities/{name}.json', 'names no ability of the catalog')
            if not isinstance(file, list) or not file: refuse(f'abilities/{name}.json', 'not a list of cases')
            for case in file:
                self.check_case(self.ability(name), case, f'abilities/{name}.json · {case.get("case") if isinstance(case, dict) else "a case"}')
                cases += 1
        return cases

    def check_case(self, ability, case, where):
        members(case, {'case', 'about', 'given', 'call', 'expect'}, where)
        if not isinstance(case['case'], str) or not case['case']: refuse(where, 'a case that is not named')
        self.check_given(case, where)
        members(case['call'], {'name', 'input'}, f'{where} · call')
        if case['call']['name'] != ability['name']: refuse(where, f'calls `{case["call"]["name"]}` in the file of `{ability["name"]}`')
        expect = case['expect']
        if not isinstance(expect, dict): refuse(where, 'an expectation that is not an object')
        code = expect['refused'].get('code') if isinstance(expect.get('refused'), dict) else None
        found = fault(case['call']['input'], ability['input'], 'input')
        if found and code != 'invalid-input': refuse(where, found)
        if self.over_cap(ability, case['call']['input']) and code not in BEFORE_CAPS | {'over-limit'}: refuse(where, 'an input past a cap of limits.json that is not refused as `over-limit`, nor by a rule §6 checks before the caps')
        if self.unstorable(ability, case['call']['input']) and code not in BEFORE_CAPS: refuse(where, 'a text the domain cannot store that is not refused as `invalid-input`')
        if isinstance(case['call']['input'], dict) and case['call']['input'].get('treeId') in case['given'].get('proposed', []) and code != 'one-proposal':
            refuse(where, 'a proposal about a roadmap the turn has proposed about that is not refused `one-proposal`')
        if 'refused' in expect: return self.check_refusal(ability, case, where, found)
        kind = {'proposes': 'proposal', 'drafts': 'draft'}.get(ability['agent'], 'read' if ability['class'] == 'read' else 'write')
        wanted = {'read': [['result']], 'proposal': [['folded', 'proposal', 'result']], 'write': [['result', 'writes']], 'draft': [['draft', 'result']]}[kind]
        if sorted(expect) not in wanted: refuse(where, f'a {kind} that expects `{" ".join(sorted(expect))}` where it expects `{" ".join(wanted[0])}`')
        result = fault(expect['result'], result_schema(ability), 'result')
        if result: refuse(where, result)
        if kind == 'proposal': return self.check_proposal(case, where)
        if kind == 'draft': return self.check_draft(case, where)
        if kind == 'write': return self.check_write(ability, case, where)
        size = len(canonical(expect['result'], where))
        if size > ability['result']['maxBytes']: refuse(where, f'a result of {size} bytes, past {ability["result"]["maxBytes"]}')
        check_page(expect['result'], where)
        for row in expect['result'].get('trees', []):
            if row.get('frontier') and row.get('counts') and len(row['frontier']) != min(row['counts']['available'], FRONTIER_TITLES): refuse(where, f'`{row["id"]}`\'s frontier, which is not the first {FRONTIER_TITLES} titles of its {row["counts"]["available"]} available steps')
        tree = next((tree for tree in case['given']['trees'] if tree['id'] == case['call']['input'].get('treeId')), None)
        if tree is None: return
        nodes = {node['id']: node for node in tree['nodes']}
        guides = sum(1 for each in case['given']['trees'] if each['meta'] and each['meta']['guide']) + sum(1 for each in case['given'].get('folders', []) if each['guide'])
        sequence = {'get_tree': 1 + guides + sum(node['present'] for node in tree['nodes']), 'get_nodes': len(case['call']['input'].get('nodeIds', [])), 'find_nodes': sum(node['present'] for node in tree['nodes'])}.get(ability['name'])
        if sequence is not None and 'nextCursor' in expect['result'] and int(expect['result']['nextCursor'].split('.')[0]) >= sequence: refuse(where, f'a `nextCursor` past the {sequence} objects of the read\'s sequence')
        for item in expect['result'].get('steps', []):
            if item['id'] not in nodes or not nodes[item['id']]['present']: refuse(where, f'a step `{item["id"]}` the roadmap does not hold')
            check_projection(item, nodes[item['id']], checklist_of(case['given'], tree['id'], item['id']), where)
        if ability['name'] == 'get_tree': self.check_opening(expect['result'], tree, case['given'].get('folders', []), case['call']['input'], where)
        if ability['name'] == 'find_nodes': check_found(expect['result'], tree, case['call']['input'], where)
        if ability['name'] == 'get_progress': self.check_completions(expect['result']['completed'], where)

    # What opens get_tree's answer (§5.1): on the first page the roadmap's header, its steps counted by state and again for
    # each kind it shows; then its guides; and a page that goes on past a step is never the first, since a roadmap that does
    # not fit one page gives its header and guides alone there.
    def check_opening(self, page, tree, folders, input, where):
        if ('tree' in page) != ('cursor' not in input): refuse(where, 'a header on a page other than the first, or none on it')
        self.check_guides(page['guides'], tree, folders, 'nextCursor' not in page and 'cursor' not in input, where)
        if 'tree' not in page: return
        if page['steps'] and 'nextCursor' in page: refuse(where, 'a first page that holds some of the roadmap\'s steps, where it holds them all or none')
        header, present = page['tree'], [node for node in tree['nodes'] if node['present']]
        if header['title'] != tree['meta']['title']: refuse(where, 'a header whose title is not the roadmap\'s')
        hues = {kind['id']: kind['hue'] for kind in tree['kinds']}
        for counts, steps, whose in [(header['counts'], present, 'the roadmap')] + [(kind['counts'], [node for node in present if node['color'] == hues.get(kind['id'], kind['hue'])], f'its kind `{kind["id"]}`') for kind in header['kinds']]:
            if counts['total'] != len(steps) or sum(counts[state] for state in COUNTS[1:]) != len(steps): refuse(where, f'counts that do not come to the {len(steps)} steps {whose} holds')
        if len(page['steps']) != len(present) or any('state' not in step for step in page['steps']): return
        done = {'done': 'complete'}
        for state in COUNTS[1:]:
            shown = sum(step['state'] == done.get(state, state) for step in page['steps'])
            if header['counts'][state] != shown: refuse(where, f'a count of {header["counts"][state]} steps {state}, where the page shows {shown}')

    # The guides Coach reads, as the server's get_tree gives them: each `{treeId, title, text, yours}`; on a roadmap the
    # person owns, at most eight, farthest first, so its own last where it has one; on one they only read, its own alone. A
    # page that goes on, or that a cursor names, may hold only some of them. Before the eight stands the guide of the folder
    # the roadmap is in, `{folderId, title, text, yours}`, which only its owner has.
    def check_guides(self, guides, tree, folders, whole, where):
        given = {folder['id']: folder for folder in folders if folder['present'] and folder['guide']}
        for guide in guides[1:]:
            if 'folderId' in guide: refuse(where, 'a folder\'s guide that does not stand first')
        for guide in guides[:1]:
            if 'folderId' not in guide: continue
            folder = given.get(guide['folderId'])
            if folder is None or not tree['own']: refuse(where, f'the guide of `{guide["folderId"]}`, no folder of the person\'s that the roadmap can be in')
            if 'part' not in guide and guide != {'folderId': folder['id'], 'title': folder['name'], 'text': folder['guide'], 'yours': True}: refuse(where, f'a guide of `{folder["id"]}` that is not its words')
            if 'part' in guide and not within(guide['text'], folder['guide'], guide['part'], guide['parts']): refuse(where, f'a guide of `{folder["id"]}` that is not its words')
            guides = guides[1:]
        if len(guides) > 8: refuse(where, 'more than eight guides')
        for guide in guides:
            if 'part' in guide: continue
            if sorted(guide) != ['text', 'title', 'treeId', 'yours'] or not guide['text']: refuse(where, f'a guide of `{guide["treeId"]}` that is not its words')
        own = tree['meta']['guide']
        for guide in guides:
            if guide['treeId'] != tree['id']: continue
            if 'part' not in guide and guide['text'] != own or 'part' in guide and not within(guide['text'], own, guide['part'], guide['parts']): refuse(where, 'a guide of the roadmap that is not its own words')
        ids = [guide['treeId'] for guide in guides]
        if whole and own and ids[-1:] != [tree['id']]: refuse(where, 'guides whose last is not the roadmap\'s own')
        if not tree['own'] and (set(ids) - {tree['id']} or any(guide.get('yours') for guide in guides)): refuse(where, 'guides of a roadmap the person only reads other than its own alone, not theirs')

    # Completions come newest first, in id byte order at one date, and those of no date last (§5.1).
    def check_completions(self, completed, where):
        if completed != sorted(completed, key=lambda item: (item['at'] is None, -(item['at'] or 0), item['id'].encode())): refuse(where, 'completions that are not newest first, in id byte order at one date, and those of no date last')

    def check_given(self, case, where):
        drafts = self.ability(case['call']['name'])['agent'] == 'drafts' if isinstance(case.get('call'), dict) and case['call'].get('name') in [ability['name'] for ability in self.catalog['abilities']] else False
        members(case['given'], {'trees', 'draft'} if drafts else {'trees'}, f'{where} · given', {'held', 'folders', 'ids', 'subtasks', 'stamps', 'seen', 'words', 'proposed'})
        if drafts and case['given']['draft'] is not None: self.check_draft_shape(case['given']['draft'], f'{where} · given.draft')
        proposed = case['given'].get('proposed', [])
        if not isinstance(proposed, list) or not all(isinstance(tree, str) for tree in proposed): refuse(where, '`proposed` that is not a list of roadmaps')
        for key in ('stamps', 'seen'):
            stamps = case['given'].get(key, [])
            if not isinstance(stamps, list): refuse(where, f'`{key}` that are not a list')
            for record in stamps:
                members(record, STAMPS, f'{where} · {key}')
                if not isinstance(record['f'], dict) or not all(isinstance(stamp, str) for stamp in record['f'].values()) or not (record['life'] is None or isinstance(record['life'], str)):
                    refuse(where, f'{key} of `{record["t"]}` `{record["id"]}` that are not stamps')
        trees = case['given']['trees']
        if not isinstance(trees, list): refuse(where, '`trees` that are not a list')
        folders = case['given'].get('folders', [])
        for folder in folders: members(folder, FOLDER, f'{where} · a given folder')
        for tree in trees:
            members(tree, TREE, f'{where} · a given tree', {'folder'})
            if tree.get('folder') is not None and tree['folder'] not in [folder['id'] for folder in folders]: refuse(where, f'`{tree["id"]}` in `{tree["folder"]}`, a folder the case does not give')
            for key, (required, optional) in [('nodes', NODE), ('edges', EDGE), ('kinds', KIND), ('marks', MARK), ('pointers', POINTER)]:
                for item in tree[key]: members(item, required, f'{where} · {tree["id"]}.{key}', optional)
        self.check_words(case['given'].get('words', []), trees, f'{where} · words')
        ids = [tree['id'] for tree in trees]
        if len(set(ids)) != len(ids): refuse(where, 'a roadmap given twice')
        if case['about'] is not None and case['about'] not in ids: refuse(where, f'`about` names `{case["about"]}`, a roadmap not given')
        for held in case['given'].get('held', []):
            members(held, {'tree', 'step'}, f'{where} · held')
            if held['tree'] not in ids: refuse(where, f'a held step of `{held["tree"]}`, a roadmap not given')
            node = next((node for node in trees[ids.index(held['tree'])]['nodes'] if node['id'] == held['step']), None)
            if node is None or node['present']: refuse(where, f'a held step `{held["step"]}` that its roadmap does not hold as removed')
        for item in case['given'].get('subtasks', []):
            members(item, {'tree', 'step', 'label', 'done'}, f'{where} · subtasks')
            if item['tree'] not in ids: refuse(where, f'a subtask of `{item["tree"]}`, a roadmap not given')
            if not any(node['id'] == item['step'] for node in trees[ids.index(item['tree'])]['nodes']): refuse(where, f'a subtask of `{item["step"]}`, a step its roadmap does not hold')
        minted = case['given'].get('ids', [])
        if not isinstance(minted, list) or not all(isinstance(id, str) and id for id in minted) or len(set(minted)) != len(minted): refuse(where, '`ids` that are not distinct ids')

    # §5 The steps' words a turn has read, a step each: its description, its web links or both.
    def check_words(self, words, trees, where):
        if not isinstance(words, list): refuse(where, 'not a list')
        for each in words:
            members(each, {'tree', 'step'}, where, {'description', 'links'})
            if not {'description', 'links'} & set(each): refuse(where, f'nothing read of `{each["step"]}`')
            if not any(tree['id'] == each['tree'] and node['id'] == each['step'] for tree in trees for node in tree['nodes']): refuse(where, f'words of `{each["step"]}`, a step no given roadmap holds')
        steps = [(each['tree'], each['step']) for each in words]
        if len(set(steps)) != len(steps): refuse(where, 'a step twice')

    # §6 rule 9: whether an `update_node`'s input or a proposal's change replaces a description or web links that a step of the
    # given roadmap holds, not empty, and that the turn has not read as they stand.
    def replaces_unread(self, case, change):
        given, id = case['given'], change.get('nodeId')
        step = next((node for tree in given['trees'] if tree['id'] == case['call']['input']['treeId'] for node in tree['nodes'] if node['id'] == id and node['present']), None)
        read = next((each for each in given.get('words', []) if (each['tree'], each['step']) == (case['call']['input']['treeId'], id)), {})
        sent = {key: change[key] for key in ('description', 'links') if key in change}
        if 'links' in sent: sent['links'] = [{'url': link['url'].strip(), 'label': link.get('label', '')} for link in sent['links']]
        return step is not None and any(step[key] and value != step[key] and read.get(key) != step[key] for key, value in sent.items())

    # Whether a value the call sends passes a cap of limits.json, which the ability must refuse as `over-limit`.
    def over_cap(self, ability, input):
        if ability['name'] != 'propose_roadmap_change': return ability['class'] != 'read' and self.step_over(input)
        changes = input.get('changes') if isinstance(input.get('changes'), list) else []
        caps = self.limits['limits']
        return self.change_over(changes) is not None or len(changes) > caps['proposalChanges']['max'] or len(canonical(changes, ability['name'])) > caps['proposalChangesBytes']['max']

    # A value is measured as the domain stores it: an address after its trim, every text in Unicode code points.
    def step_over(self, fields, kind=False):
        caps = {name: limit['max'] for name, limit in self.limits['limits'].items()}
        def text(value, cap): return isinstance(value, str) and len(value) > caps[cap]
        if kind: return text(fields.get('label'), 'kindLabel') or text(fields.get('description'), 'kindDescription')
        links = fields.get('links') if isinstance(fields.get('links'), list) else []
        subtasks = fields.get('subtasks') if isinstance(fields.get('subtasks'), list) else []
        def trimmed(value): return value.strip(TRIM) if isinstance(value, str) else None
        return (text(fields.get('label'), 'label') or text(fields.get('description'), 'description') or len(links) > caps['webLinks']
                or any(isinstance(link, dict) and (text(trimmed(link.get('url')), 'webLinkAddress') or text(link.get('label'), 'webLinkLabel')) for link in links)
                or any(text(trimmed(item), 'subtaskLabel') for item in subtasks))

    # Whether a direct write, or a draft's fill, sends a text the domain cannot store; a fill stores a link's address as the
    # form's link sheet writes what a person types, escaped (§6.2), so its address is no text it stores as sent.
    def unstorable(self, ability, fields):
        if ability['agent'] not in ('runs', 'drafts') or ability['class'] == 'read': return False
        links = fields.get('links') if isinstance(fields.get('links'), list) else []
        subtasks = fields.get('subtasks') if isinstance(fields.get('subtasks'), list) else []
        stored = ('label',) if ability['agent'] == 'drafts' else ('url', 'label')
        texts = [fields.get('label'), fields.get('description'), *subtasks] + [link.get(key) for link in links if isinstance(link, dict) for key in stored]
        return any(isinstance(text, str) and UNSTORABLE.search(text) for text in texts)

    # Whether a direct write would pass its roadmap's caps of steps, links or subtasks (§6 rule 4), counted alive as the
    # engine counts them: each step present or under a delete the person can still undo, each live link, and each subtask
    # of the roadmap's checklists.
    def count_over(self, ability, case):
        input = case['call']['input']
        tree = next((tree for tree in case['given']['trees'] if tree['id'] == input.get('treeId')), None)
        if ability['name'] == 'propose_roadmap_change' and tree is not None:
            at = case['expect'].get('refused', {}).get('at')
            changes = input.get('changes', [])[:at + 1] if isinstance(at, int) else []
            caps = self.limits['limits']
            held = {each['step'] for each in case['given'].get('held', []) if each['tree'] == tree['id']}
            steps = sum(1 for node in tree['nodes'] if node['present'] or node['id'] in held)
            steps += sum(1 if change.get('op') == 'add_step' else len(change.get('parts', [])) - 1 if change.get('op') == 'split' else 0 for change in changes)
            links = sum(1 for edge in tree['edges'] if edge['present']) + sum(len(set(change.get('prerequisites', []))) if change.get('op') == 'add_step' else 1 if change.get('op') == 'connect' else 0 for change in changes)
            kinds = sum(1 for kind in tree['kinds'] if kind['present']) + sum(1 for change in changes if change.get('op') == 'add_kind')
            return steps > caps['steps']['max'] or links > caps['links']['max'] or kinds > caps['kinds']['max']
        adding = {'create_node': (1, len(set(input.get('prerequisites', []))), 0), 'connect': (0, 1, 0),
                  'update_node': (0, 0, len(input.get('subtasks', [])))}.get(ability['name'])
        if tree is None or adding is None: return False
        held = {each['step'] for each in case['given'].get('held', []) if each['tree'] == tree['id']}
        steps = sum(1 for node in tree['nodes'] if node['present'] or node['id'] in held)
        links = sum(1 for edge in tree['edges'] if edge['present'])
        subtasks = sum(1 for each in case['given'].get('subtasks', []) if each['tree'] == tree['id'])
        caps = self.limits['limits']
        return steps + adding[0] > caps['steps']['max'] or links + adding[1] > caps['links']['max'] or subtasks + adding[2] > caps['subtasks']['max']

    # The index of the first change that sends a value past a cap, or None.
    def change_over(self, changes):
        for index, change in enumerate(changes):
            if not isinstance(change, dict): continue
            parts = change.get('parts') if isinstance(change.get('parts'), list) else []
            if self.step_over(change, change.get('op') in ('add_kind', 'rename_kind')) or any(isinstance(part, dict) and self.step_over(part) for part in parts): return index
        return None

    def check_refusal(self, ability, case, where, shape):
        beside = sorted(set(case['expect']) - {'refused'})
        if beside: refuse(where, f'a refusal beside `{beside[0]}`')
        refusal = case['expect']['refused']
        members(refusal, {'code'}, f'{where} · refused', {'at', 'id'})
        code, input, given = refusal['code'], case['call']['input'], case['given']
        if code == 'one-proposal':
            if ability['agent'] != 'proposes' or input.get('treeId') not in given.get('proposed', []): refuse(where, '`one-proposal` for a roadmap the turn has not proposed about')
            if refusal != {'code': code, 'id': input['treeId']}: refuse(where, '`one-proposal` that names no roadmap, or carries an `at`')
            return
        if code not in self.spec.codes: refuse(where, f'`{code}`, which is no refusal code of §6.1')
        if (code == 'no-draft') != (ability['agent'] == 'drafts' and given.get('draft') is None):
            refuse(where, '`no-draft` for a form that is open' if code == 'no-draft' else 'a closed form whose call is not refused `no-draft`')
        if 'id' in refusal and (not isinstance(refusal['id'], str) or not refusal['id']): refuse(where, 'an `id` that is not an id')
        trees = {tree['id']: tree for tree in given['trees']}
        tree = trees.get(input.get('treeId'))
        if code == 'unknown-roadmap' and tree is not None: refuse(where, '`unknown-roadmap` for a roadmap the case gives')
        if code == 'roadmap-unavailable' and (tree is None or tree['read'] != 'unread'): refuse(where, '`roadmap-unavailable` for a roadmap the device holds whole')
        if code == 'not-owner' and (tree is None or tree['own']): refuse(where, '`not-owner` for a roadmap the person owns')
        if code == 'out-of-scope' and case['about'] in (None, input.get('treeId')): refuse(where, '`out-of-scope` for a write to the conversation\'s roadmap')
        if code == 'roadmap-not-ready' and refusal.get('id') not in {held['step'] for held in given.get('held', [])}: refuse(where, '`roadmap-not-ready` that names no held step')
        if code == 'over-limit' and not (self.over_cap(ability, input) or self.count_over(ability, case)): refuse(where, '`over-limit` for a call that passes no cap of limits.json')
        if code == 'roadmap-changed' and ability['agent'] == 'proposes' and not self.moved(given):
            refuse(where, '`roadmap-changed` where the turn saw every register at the copy\'s stamp')
        if code == 'not-read':
            sent = input['changes'] if ability['agent'] == 'proposes' else [input]
            change = next(iter(sent[refusal.get('at', 0):]), {})
            if refusal.get('id') != change.get('nodeId') or not self.replaces_unread(case, change): refuse(where, '`not-read` for a call that replaces no unread words of the step it names')
        if code == 'takes-every-start':
            change = input['changes'][refusal['at']] if isinstance(refusal.get('at'), int) and 0 <= refusal['at'] < len(input.get('changes', [])) else {}
            if change.get('op') != 'remove_step' or refusal.get('id') != change.get('nodeId'): refuse(where, '`takes-every-start` on no `remove_step` of the step it names')
        if ability['agent'] != 'proposes':
            if 'at' in refusal: refuse(where, 'an `at` on a refusal of no proposal')
            if code == 'over-limit':
                named = None if ability['name'] == 'create_node' else input.get('nodeId')
                wanted = named if self.step_over(input) else input.get('treeId')
                def said(id): return f'`{id}`' if id is not None else 'none'
                if refusal.get('id') != wanted: refuse(where, f'an `over-limit` that names {said(refusal.get("id"))}, where §6.1 names {said(wanted)}')
            return
        changes = input.get('changes') if isinstance(input.get('changes'), list) else []
        count = self.limits['limits']['proposalChanges']['max']
        if code == 'over-limit' and refusal.get('id') == input.get('treeId') and self.count_over(ability, case): return
        first = self.change_over(changes) if code == 'over-limit' else None
        at = first if first is not None and first < count else count if code == 'over-limit' and len(changes) > count else None
        whole = code in CALL_CODES or code == 'over-limit' and at is None
        if whole and 'at' in refusal: refuse(where, f'an `at` on `{code}`, which refuses the whole call')
        if whole: return
        if 'at' not in refusal: refuse(where, f'no `at` on `{code}`, which refuses a change')
        if type(refusal['at']) is not int or not 0 <= refusal['at'] < len(changes): refuse(where, f'an `at` of {refusal["at"]}, past the changes sent')
        if at is not None and refusal['at'] != at: refuse(where, f'an `at` of {refusal["at"]} on `over-limit`, where change {at} is the first past a cap')
        if code == 'over-limit' and at == count and 'id' in refusal: refuse(where, 'an `id` on a refusal of the count of changes')
        shaped = re.match(r'^input\.changes\[(\d+)\]', shape or '')
        if shaped and int(shaped[1]) != refusal['at']: refuse(where, f'an `at` of {refusal["at"]} on a Shape refusal of changes[{shaped[1]}]')

    # §6.2: a draft as the case gives and expects it, the form's step, texts, a hue, two lists of steps and the links.
    def check_draft_shape(self, draft, where):
        members(draft, DRAFT, where)
        hues = next(entry for entry in self.registry['types'] if entry['type'] == 'kind')['fields']['hue']['domain']['enum']
        if not all(isinstance(draft[key], str) for key in ('step', 'label', 'description')) or draft['color'] not in hues: refuse(where, 'a draft whose texts are not texts or whose colour is no hue')
        for side in ('requires', 'opens'):
            if not isinstance(draft[side], list) or not all(isinstance(id, str) for id in draft[side]) or len(set(draft[side])) != len(draft[side]): refuse(where, f'`{side}` that are not distinct ids')
        for link in draft['links']: members(link, {'url', 'label'}, f'{where}.links')

    # §6.2: a fill keeps the draft's step, writes each field it names as the domain stores it and no other, and answers the
    # fields whose value changed, in the form's order. How the form's link sheet writes an address is the executors' to
    # claim: here a link's address is the one the call names, written in its place, and its title the one it sends.
    def check_draft(self, case, where):
        before, after, input = case['given']['draft'], case['expect']['draft'], case['call']['input']
        self.check_draft_shape(after, f'{where} · draft')
        if after['step'] != before['step']: refuse(where, 'a draft whose step is not the form\'s')
        named = [field for field in DRAFT_FIELDS if field in input]
        def stored(field):
            if field in ('label', 'description'): return input[field]
            if field in ('requires', 'opens'): return list(dict.fromkeys(input[field]))
            if field == 'links': return [{'url': stored_link['url'], 'label': link.get('label', '')} for link, stored_link in zip(input['links'], after['links'])] if len(after['links']) == len(input['links']) else None
            return after['color']
        key = {'kind': 'color'}
        for field in DRAFT_FIELDS:
            held = after[key.get(field, field)]
            if field not in named and held != before[key.get(field, field)]: refuse(where, f'`{field}` changed, which the call does not name')
            if field in named and held != stored(field): refuse(where, f'`{field}` that is not the call\'s as the domain stores it')
        changed = [field for field in named if after[key.get(field, field)] != before[key.get(field, field)]]
        if case['expect']['result']['filled'] != changed: refuse(where, f'filled {case["expect"]["result"]["filled"]}, where the call changed {changed}')
        if not changed: refuse(where, 'a fill that changed nothing, which §6.2 refuses `no-change`')

    def check_write(self, ability, case, where):
        writes, result, ids = case['expect']['writes'], case['expect']['result'], case['given'].get('ids', [])
        allowed = self.spec.actions[ability['name']][0]
        if not isinstance(writes, list) or not writes: refuse(where, 'writes that are not a list of actions')
        for write in writes:
            members(write, {'action', 'input'}, f'{where} · writes')
            if write['action'] not in self.actions.shapes: refuse(where, f'writes `{write["action"]}`, which is no action of the domain')
            if write['action'] not in allowed: refuse(where, f'writes `{write["action"]}`, where §6 gives {ability["name"]} {sorted(allowed)}')
            required, keys = self.actions.shapes[write['action']]
            if not isinstance(write['input'], dict) or not required <= set(write['input']) <= keys: refuse(where, f'a `{write["action"]}` whose input is not of the shape the domain\'s cases give it')
        if ability['name'] == 'update_node' and self.replaces_unread(case, case['call']['input']): refuse(where, 'words replaced that the turn has not read, which §6 refuses `not-read`')
        if ability['name'] == 'create_node' and (ids[:1] != [result['nodeId']] or writes[0]['input'].get('id') != result['nodeId'] or len(ids) != 1):
            refuse(where, 'a new step whose id is not the one id minted')

    def check_proposal(self, case, where):
        expect, changes, ids, given = case['expect'], case['call']['input']['changes'], case['given'].get('ids', []), case['given']
        if not ids or expect['result']['proposalId'] != ids[0]: refuse(where, 'a `proposalId` that is not the first id minted')
        members(expect['proposal'], {'changes', 'base'}, f'{where} · proposal')
        refs = {}
        for change in changes:
            for given_ref in [change.get('ref')] + [part.get('ref') for part in change.get('parts', [])]:
                if given_ref is not None: refs[given_ref] = ids[1 + len(refs)] if 1 + len(refs) < len(ids) else None
        if len(ids) != 1 + len(refs) or None in refs.values(): refuse(where, f'{len(ids)} ids minted, where the proposal and its {len(refs)} refs take {1 + len(refs)}')
        def name(value): return refs.get(value, value) if isinstance(value, str) else value
        def minted(change, op):
            return {('kind' if key == 'ref' and op == 'add_kind' else 'nodeId' if key == 'ref' else key):
                    name(member) if key in NAMES or key == 'ref' else [name(each) for each in member] if key == 'prerequisites'
                    else [minted(part, None) for part in member] if key == 'parts' else member for key, member in change.items()}
        if expect['proposal']['changes'] != [minted(change, change['op']) for change in changes]: refuse(where, 'a record whose changes are not the call\'s with each ref under its minted id')
        unread = next((at for at, change in enumerate(changes) if self.replaces_unread(case, change)), None)
        if unread is not None: refuse(where, f'words replaced by change {unread} that the turn has not read, which §6 refuses `not-read`')
        removed = []
        for change in changes:
            if change['op'] in ('remove_step', 'split'): removed.append(name(change['nodeId']))
            if change['op'] == 'merge': removed.append(name(change['removeId']))
        if [entry['nodeId'] for entry in expect['result']['removes']] != removed: refuse(where, f'removes of {[entry["nodeId"] for entry in expect["result"]["removes"]]}, where the changes remove {removed}')
        tree = next((tree for tree in given['trees'] if tree['id'] == case['call']['input']['treeId']), None)
        nodes = {node['id']: node for node in tree['nodes']} if tree else {}
        entries, named = iter(expect['result']['removes']), set()
        for change in changes:
            if change['op'] in ('remove_step', 'split', 'merge'):
                entry = next(entries)
                node = nodes.get(entry['nodeId'])
                if node and entry['nodeId'] not in named and (entry['label'], entry['descriptionChars'], entry['links']) != (node['label'], len(node['description']), len(node['links'])):
                    refuse(where, f'a removes entry for `{entry["nodeId"]}` that is not the step as the roadmap holds it')
            named |= {name(change[field]) for field in ('nodeId', 'removeId') if field in change}
        self.check_base(case, expect['proposal']['base'], tree, set(refs.values()), where)
        members(expect['folded'], {'kinds', 'steps'}, f'{where} · folded')
        for kind in expect['folded']['kinds']: members(kind, FOLDED_KIND, f'{where} · folded.kinds')
        for step in expect['folded']['steps']: members(step, FOLDED_STEP, f'{where} · folded.steps')
        hues = [kind['hue'] for kind in expect['folded']['kinds']]
        if len(set(hues)) != len(hues): refuse(where, 'folded kinds that share a hue')
        added = {name(change['ref']) for change in changes if change['op'] == 'add_step'} | {name(part['ref']) for change in changes if change['op'] == 'split' for part in change['parts']}
        kept = ({node['id'] for node in tree['nodes'] if node['present']} | added) - set(removed) if tree else set()
        if {step['id'] for step in expect['folded']['steps']} != kept: refuse(where, f'folded steps {sorted(step["id"] for step in expect["folded"]["steps"])}, where the changes leave {sorted(kept)}')

    # §7 A proposal's base: every register it names with the copy's stamp, null for a record the copy does not hold, the
    # being there of every step a change names, and, where the turn saw a register, the stamp it saw.
    def check_base(self, case, base, tree, minted, where):
        stamps = {(record['scope'], record['t'], json.dumps(record['id'])): record for record in case['given'].get('stamps', [])}
        seen = {(record['scope'], record['t'], json.dumps(record['id'])): record for record in case['given'].get('seen', [])}
        def stamp_of(table, entry):
            scope = f'self/overlay/{tree["id"]}' if entry['t'] == 'progress' else f'tree/{tree["id"]}'
            record = table.get((scope, entry['t'], json.dumps(entry['id'])))
            if record is None: return False, None
            return (record['life'] is not None, record['life']) if entry['register'] == 'life' else (entry['register'] in record['f'], record['f'].get(entry['register']))
        holds = {('node', node['id']) for node in tree['nodes']} | {('edge', json.dumps([edge['from'], edge['to']])) for edge in tree['edges']} \
            | {('kind', kind['id']) for kind in tree['kinds']} | {('progress', mark['node']) for mark in tree['marks']}
        if not isinstance(base, list): refuse(where, 'a base that is not a list')
        for entry in base:
            members(entry, BASE, f'{where} · proposal.base')
            if entry['t'] not in BASE_TYPES: refuse(where, f'a base register of `{entry["t"]}`, which is no type a change writes')
            key = (entry['t'], entry['id'] if isinstance(entry['id'], str) else json.dumps(entry['id']))
            if key in holds:
                held, stamp = stamp_of(stamps, entry)
                if not held or entry['stamp'] != stamp: refuse(where, f'a base stamp of `{entry["id"]}` {entry["register"]} that is not the one the copy holds')
                saw, seen_stamp = stamp_of(seen, entry)
                if saw and seen_stamp != stamp: refuse(where, f'`{entry["id"]}` {entry["register"]} accepted, which the turn saw at another stamp than the copy\'s')
            elif entry['stamp'] is not None: refuse(where, f'a base stamp of `{entry["id"]}`, a record the copy does not hold')
        lives = {entry['id'] for entry in base if entry['t'] == 'node' and entry['register'] == 'life'}
        for change in case['call']['input']['changes']:
            for step in [change.get('removeId'), change.get('prerequisiteId'), *change.get('prerequisites', []), None if change['op'] == 'add_step' else change.get('nodeId')]:
                if isinstance(step, str) and not REF.match(step) and step not in lives: refuse(where, f'no base register of the being there of `{step}`, a step a change names')

    # Whether the turn saw a register at another stamp than the copy holds.
    def moved(self, given):
        stamps = {(record['scope'], record['t'], json.dumps(record['id'])): record for record in given.get('stamps', [])}
        for record in given.get('seen', []):
            copy = stamps.get((record['scope'], record['t'], json.dumps(record['id'])))
            if copy is None: continue
            if record['life'] is not None and record['life'] != copy['life']: return True
            if any(field in copy['f'] and copy['f'][field] != stamp for field, stamp in record['f'].items()): return True
        return False

    # --- what a turn saw, and what it opens with
    # §5 What a read saw: a read ability's call over the case's roadmaps, and stamps the copy holds.
    def check_seen(self):
        if not isinstance(self.seen, list) or not self.seen: refuse(SEEN, 'not a list of cases')
        reads = {ability['name'] for ability in self.catalog['abilities'] if ability['class'] == 'read'}
        for case in self.seen:
            where = f'{SEEN} · {case.get("case") if isinstance(case, dict) else "a case"}'
            members(case, {'case', 'about', 'given', 'call', 'expect'}, where)
            self.check_given(case, where)
            members(case['call'], {'name', 'input'}, f'{where} · call')
            if case['call']['name'] not in reads: refuse(where, f'`{case["call"]["name"]}`, which is no read')
            if not isinstance(case['expect'], dict) or sorted(case['expect']) != ['seen', 'words'] or not isinstance(case['expect']['seen'], list): refuse(where, 'an expectation that is not what a read saw')
            held = [json.dumps(record, sort_keys=True) for record in case['given'].get('stamps', [])]
            for record in case['expect']['seen']:
                if json.dumps(record, sort_keys=True) not in held: refuse(where, f'stamps of `{record.get("t")}` `{record.get("id")}` the copy does not hold')
            self.check_words(case['expect']['words'], case['given']['trees'], f'{where} · words read')
            before = {(each['tree'], each['step']): each for each in case['given'].get('words', [])}
            stands = {(tree['id'], node['id']): node for tree in case['given']['trees'] for node in tree['nodes']}
            for each in case['expect']['words']:
                key = (each['tree'], each['step'])
                for field in {'description', 'links'} & set(each):
                    if each[field] not in (before.get(key, {}).get(field), stands[key][field]): refuse(where, f'a `{field}` of `{each["step"]}` that is neither what the step holds nor what the turn had read')
        return len(self.seen)

    # D-8 The setting: the roadmap a conversation is about, by its id and the title the device holds, and whether it is the
    # person's own; and the step it started from while the roadmap shows it; none about all of the person's roadmaps.
    def check_setting(self):
        if not isinstance(self.setting, list) or not self.setting: refuse(SETTING, 'not a list of cases')
        for case in self.setting:
            where = f'{SETTING} · {case.get("case") if isinstance(case, dict) else "a case"}'
            members(case, {'case', 'about', 'step', 'given', 'expect'}, where)
            self.check_given(case, where)
            tree = next((tree for tree in case['given']['trees'] if tree['id'] == case['about']), None)
            if case['step'] is not None and tree is None: refuse(where, 'a conversation about all roadmaps started from a step')
            shown = next((node for node in tree['nodes'] if node['present'] and node['id'] == case['step']), None) if tree else None
            setting = {'roadmap': {'id': tree['id'], 'title': tree['meta'] and tree['meta']['title'], 'yours': tree['own']}} if tree else None
            if shown: setting['step'] = {'id': shown['id'], 'label': shown['label']}
            if case['expect'] != {'setting': setting}: refuse(where, f'a setting other than {setting}')
        return len(self.setting)

if __name__ == '__main__':
    try:
        contract = Contract.read()
        cases = contract.check()
    except ValueError as error: sys.exit(str(error))
    print(f'{len(contract.catalog["abilities"])} abilities of {VERSION} as §4 lists them, in the shared vocabulary; {len(contract.limits["limits"])} caps as §6, '
          f'the registry and the web hold them; {cases} vectors in {len(contract.files) + 2} files well formed, the setting\'s and what a read saw among them')
