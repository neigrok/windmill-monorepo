#!/usr/bin/env python3
# Holds Talk's stories to the specification by a second derivation, reference.py, which generate.py never reads.
import argparse
import copy
import importlib.util
import json
from pathlib import Path
import re

ROOT = Path(__file__).parent
CONTRACT = ROOT.parent.parent


def module(name, path):
    spec = importlib.util.spec_from_file_location(name, path)
    loaded = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(loaded)
    return loaded


wire = module('ai_wire', CONTRACT / 'ai' / 'check.py')
reference = module('talk_reference', ROOT / 'reference.py')
digest, utf8, WHITESPACE, PAGE_MAX = reference.digest, reference.utf8, reference.WHITESPACE, reference.PAGE_MAX
# The mark's value as the Talk contract's §2 gives it. It stands in for the registry's `talkTake` row only until
# journal/sync/journal.registry.json holds that row; then the row is what a mark is held to, and this goes.
CONTRACT_MARK = {
    'type': 'object', 'required': ['day', 'bytesBefore', 'pageDigest', 'sessions'],
    'properties': {
        'day': {'type': 'string', 'pattern': '^[0-9]{4}-[0-9]{2}-[0-9]{2}$'},
        'bytesBefore': {'type': 'number', 'integer': True, 'min': 0, 'max': 131072},
        'pageDigest': {'type': 'string', 'pattern': '^[0-9a-f]{16}$'},
        'sessions': {'type': 'array', 'maxItems': 4, 'items': {
            'type': 'object', 'required': ['callId', 'bytesSaved', 'heardAt'],
            'properties': {
                'callId': {'type': 'string', 'pattern': '^[A-Za-z0-9_-]{22}$'},
                'bytesSaved': {'type': 'number', 'integer': True, 'min': 0, 'max': 131072},
                'heardAt': {'type': 'number', 'integer': True, 'min': 0, 'max': 9007199254740991},
            }}},
    },
}

# What `unopened` carries when no door of the AI wire answered.
DOOR_CODES = {'offline'}
# Last messages of the fixtures no story plays, and why.
NOT_PLAYED = {'null_charged': '`provider_failed` before its charge is known: a take reads no money (P-6)'}
# Each clause of docs/foundation/journal-talk.md and the stories that pin it. A clause with no story, a story no
# clause names and a name that is not a story each fail the check.
PINS = {
    'pauses.json': {
        '§5.2 energy': ['a frame of silence has no energy', 'a full-scale frame has an energy of 1,073,741,824',
                        'a sum of squares of 2,399 rounds down to nothing', 'a sum of squares of 2,400 is an energy of one'],
        '§11 SPEECH_MIN': ['a frame of amplitude 103 stays under SPEECH_MIN', 'a frame of amplitude 104 passes SPEECH_MIN',
                           'an energy of 10,736 is not speech', 'an energy of 10,737 is speech'],
        '§5.2 block': ['a block\'s energy rounds down', 'the floor does not start again at a commit'],
        '§5.2 floor': ['before one whole block the floor is zero', 'a frame is judged against the blocks complete before it',
                       'the floor is the lowest of the whole blocks', 'ten blocks back a block still holds the floor',
                       'an eleventh block pushes the first out of the floor'],
        '§5.2 speech': ['ten times the floor is speech', 'one less than ten times the floor is not speech'],
        '§5.2 commit, PAUSE': ['seven quiet frames after ten of speech send one commit', 'six quiet frames send nothing',
                               'one speech frame starts a quiet run again'],
        '§5.2 commit, MIN_TURN': ['nine speech frames and a pause send nothing', 'speech frames need not be in a row',
                                  'a pause before enough speech is not kept for later'],
        '§5.2 commit, the counts start again': ['a long silence sends one commit', 'after a commit nine speech frames send nothing',
                                                'after a commit ten speech frames and a pause send the next'],
        '§5.2 a sequence too short to decide': ['an empty sequence sends nothing', 'a sequence shorter than a block sends nothing'],
    },
    'saves.json': {
        '§5.1 step 2, the mark at the press': ['the press writes the mark alone'],
        '§5.3 saving': ['the first settled turn saves the page as spoken with its mark', 'spoken words on a day with no page create it',
                        'words that a typed page holds already leave it typed'],
        '§5.3 never into another day': ['words saved after midnight stand on the day they were spoken'],
        '§5.3 the page\'s size limit': ['a page over 131,072 bytes is refused and nothing is written'],
        '§5.4 step 2, the mark cleared': ['the last save writes the page and clears the mark', 'a save of the page as it was last saved clears the mark alone',
                                          'the mark is cleared alone'],
        '§5.4 step 4, Undo': ['Undo saves the page and its source as they were and clears the mark', 'Undo on a day that had no page removes it',
                              'Undo on a day that held an answer and no words leaves the answer',
                              'signed out, Undo takes the day\'s save back and leaves the answer'],
        '§5.5 step 1, the mark at a bridge': ['a bridge adds its session to the mark alone'],
        '§5.6 writes only while the page has the digest': ['a guarded save writes while the page has the digest',
                                                         'a guarded save changes nothing once the page has changed',
                                                         'the mark is cleared on a page that has changed'],
        'engine A.3, the text it was typed over': ['words spoken over a page are sent with it, whatever has come since',
                                                    'the next settled turn is spoken over the words the take saved',
                                                    'a passage emptied after it joined a page takes out its own words alone'],
        'engine A.3, signed out': ['signed out, a take writes the day whole in the place of its earlier save, with the mark',
                                   'signed out, words spoken over a page join the one the device draws'],
    },
    'takes': {
        '§5.1 steps 2 and 3, open': ['open-and-end', 'open-refused', 'open-provider-unavailable', 'open-unopened', 'open-no-started'],
        '§5.1 step 2, a press over a standing mark': ['press-with-mark-standing', 'press-during-recovery'],
        '§5.1 step 5, a press that opens no take': ['press-refused-with-mark-standing', 'press-while-ending'],
        '§5.1 step 5, the day\'s end': ['open-near-day-end', 'open-near-day-end-full-page', 'open-within-end-wait-of-the-takes-days-end'],
        '§5.1 step 5, a late message after a press that opens no take': ['late-message-after-refused-press'],
        '§5.1 a quick open keeps what it captures and sends it at `started`, then the live audio': ['quick-open-and-end'],
        '§5.1 a quick open reads its page once its check has passed': ['quick-page-changed-before-the-check'],
        '§5.1 a quick open ended before `started`, a hold lifted (D-6)': ['quick-hold-lifted-before-the-check', 'quick-hold-lifted-before-started'],
        '§5.1 a quick open ended before `started` with no speech kept': ['quick-ended-before-the-check-without-speech',
                                                                          'quick-ended-before-started-without-speech'],
        '§5.1 a quick open refused by §4, a first `failed`, a loss or no `started` within BRIDGE_WAIT': [
            'quick-refused-by-the-check', 'quick-first-failed', 'quick-lost-before-started', 'quick-no-started'],
        '§5.1 a quick open a hold lifted with speech kept, then dropped before `started`, ends as the drop does': [
            'quick-lift-then-failed', 'quick-lift-then-unopened', 'quick-lift-then-lost', 'quick-lift-then-no-started',
            'quick-lift-then-the-day-ends-at-the-check'],
        '§5.1 a quick open leaving the foreground': ['quick-background-drops-what-it-kept'],
        '§5.1 a quick open whose microphone does not open': ['quick-microphone-not-opened'],
        '§5.1 a quick open\'s step 5 and page refusals, before the microphone opens': ['quick-near-day-end', 'quick-page-full',
                                                                                       'quick-day-end-before-the-check'],
        '§5.1 step 2, a quick open over a standing mark': ['quick-open-over-a-recovery', 'quick-refused-over-a-recovery'],
        '§5.4 step 4, a quick open withdraws Undo once its check passes': ['quick-open-withdraws-undo-once-checked',
                                                                         'undo-after-a-quick-open-that-opened-nothing'],
        '§5.3 words, a turn and its number': ['delta-after-settled', 'turn-unseen', 'multibyte', 'turn-combining'],
        '§5.3 a part in turn order': ['turn-out-of-order'],
        '§5.3 a turn that holds no text': ['turn-empty', 'turn-whitespace-alone'],
        '§5.3 the last text, whole': ['ended-text-replaces-part'],
        '§5.3 the passage and the page before it': ['open-empty-page', 'page-trailing-whitespace', 'page-crlf', 'page-astral',
                                                   'page-whitespace-alone', 'passage-empties'],
        '§5.3 the page\'s size limit': ['page-full', 'open-page-full', 'page-full-failed'],
        '§5.3 a save the store did not take': ['unsaved-turn-then-next-turn', 'unsaved-last-words-of-a-bridged-session', 'unsaved-last-save-of-an-ended-take',
                                                      'unsaved-recovery-write'],
        '§5.3 a step whose first saves landed keeps them': ['unsaved-only-the-end-waits-save-landed', 'unsaved-only-a-recoverys-write-landed'],
        '§5.3 a shown page that is not the take\'s lights no passage': ['unsaved-another-hands-page-is-not-the-takes'],
        '§5.3 a take that has saved no page reads its head from the page stored': ['unsaved-press-takes-its-head-from-the-stored-page'],
        '§5.2 the service commits a turn itself': ['turn-forced'],
        '§5.4 an end before the first `started`': ['end-while-connecting'],
        '§5.4 the causes of an end': ['end-at-take-max', 'end-before-day-end', 'end-background', 'end-microphone-taken', 'end-capture-failed',
                                     'end-limit-inside-frames', 'end-day-end-shortly-before-the-limit', 'end-day-end-and-limit-together-at-the-margin'],
        '§5.4 its day: it writes only inside it, and it ends DAY_MARGIN before midnight': [
            'end-wait-a-millisecond-late-at-the-days-end', 'end-wait-four-seconds-late-at-the-days-end', 'end-wait-later-than-the-margin',
            'zone-forward-brings-the-days-end-nearer', 'zone-leaves-the-takes-day-while-listening', 'zone-leaves-the-takes-day-while-ending',
            'end-wait-cut-at-the-days-end-after-a-bridge', 'zone-forward-while-ending-cuts-the-end-wait', 'zone-leaves-the-day-after-another-hands-change'],
        '§5.4 step 4, Undo only while the phone\'s day is the take\'s': ['undo-not-offered-in-the-next-day', 'undo-ended-by-a-zone-into-the-next-day'],
        '§5.4 step 3, no `ended`': ['end-no-ended', 'end-lost', 'end-ended-at-deadline'],
        '§5.4 step 4, Undo': ['end-undo', 'end-undo-mark-standing', 'end-undo-after-typing', 'undo-after-recovery', 'undo-during-recovery',
                              'undo-after-press-over-recovery', 'undo-refused-during-recovery'],
        '§5.4 step 4, Undo after a press that opens no take': ['undo-after-refused-press', 'undo-after-press-on-a-full-page',
                                                              'undo-after-refused-press-with-mark-standing'],
        '§5.4 step 4, Undo only while the page differs from the page found': ['undo-after-refused-take', 'undo-after-end-while-connecting',
                                                                            'undo-after-a-take-that-wrote-nothing', 'undo-after-the-passage-emptied'],
        '§5.4 step 4, an Undo the store did not take': ['undo-refused-by-another-hand', 'undo-not-saved-then-again', 'undo-refused-stays-spent-when-the-page-returns'],
        '§5.4 step 4, a press withdraws Undo whatever its saves did': ['unsaved-press-keeps-undo-withdrawn'],
        '§5.4 step 4, Undo guards on what the take or its own recovery saved': ['unsaved-restart-on-an-older-mark-moves-no-undo'],
        '§5.2 a frame captured while the microphone is closed': ['frames-while-closed'],
        'the orders of a step': ['bridge-retry-and-background-one-step', 'press-in-the-step-its-wait-ends', 'end-wait-past-a-late-wake'],
        'the clock: two saves at one instant, and an empty run of frames': ['undo-at-the-end-wait', 'frames-empty-at-the-limit'],
        '§5.4 table, `cut` with `idle`': ['cut-idle'],
        '§5.4 table, `cut` with a refusal of the next slice': ['cut-subject-exhausted', 'cut-funding-required'],
        '§5.4 table, `cut` with `paused` or `restarting`': ['cut-paused', 'cut-restarting'],
        '§5.4 table, `failed` `provider_failed`': ['bridge-provider-failed', 'end-provider-failed'],
        '§5.4 table, any other `failed`': ['failed-accounting-unavailable', 'failed-invalid-request'],
        '§5.4 an `ended` the table does not name': ['cut-unnamed', 'cut-completed-unasked'],
        '§4 a defect': ['defect-unreadable', 'defect-started-twice'],
        '§5.5 a first session lost before `started`': ['open-lost'],
        '§5.5 steps 1 and 3, a bridge': ['bridge-lost', 'bridge-lost-again'],
        '§5.2 the counts start again at a new session': ['bridge-pause-in-kept'],
        '§5.5 step 2, `concurrency_exhausted`': ['bridge-concurrency-retry', 'bridge-retry-past-wait', 'bridge-retry-unanswered'],
        '§5.5 step 3, ended meanwhile': ['bridge-ended-meanwhile', 'bridge-ended-then-lost', 'bridge-microphone-taken'],
        'INV-3 the foreground, during a bridge': ['bridge-background', 'bridge-background-retry-pending', 'bridge-ended-then-background'],
        '§5.5 step 4, no `started` or a refusal': ['bridge-no-started', 'bridge-refused', 'bridge-ended-then-wait'],
        '§5.5 step 5, the lost session\'s result': ['bridge-result-replaces', 'bridge-result-gone', 'bridge-result-unknown'],
        '§5.5 MAX_BRIDGES': ['bridge-max', 'bridge-max-while-ending'],
        '§5.6 no recovery while a take is in memory': ['end-foreground-returns'],
        '§5.6 a mark that is none to recover': ['recover-day-passed', 'recover-no-session', 'recover-no-mark', 'recover-result-after-midnight',
                                                'recover-zone-leaves-the-marks-day'],
        '§5.6 a result replaces its part': ['recover-result-replaces', 'recover-nothing-saved', 'recover-two-sessions',
                                           'recover-after-unsettled-end', 'recover-result-empty'],
        '§5.6 a result gone or unknown': ['recover-gone-keeps', 'recover-unknown-keeps'],
        '§5.6 writes only while the page has the digest': ['recover-page-changed', 'recover-same-length-edit', 'recover-changed-meanwhile',
                                                              'recovery-under-another-hands-edit-of-the-same-length'],
        '§5.6 reads repeat, and RECOVER_FOR': ['recover-still-open', 'recover-expired'],
        '§5.6 a recover while a recovery reads, and after one': ['recover-during-recovery', 'recover-at-a-due-poll',
                                                                 'undo-after-recovery-and-room-returned'],
        '§5.6 a mark that does not fit its page': ['recover-mark-cuts-a-character', 'recover-mark-past-the-page', 'recover-mark-that-stops-short',
                                                    'recover-mark-whose-space-is-a-newline', 'recover-mark-of-no-words-under-a-page-with-some',
                                                    'recover-mark-found-not-to-fit-at-an-answer'],
        '§5.6 a recovery an uncommitted write ended reads on': ['unsaved-last-answer-is-read-again', 'unsaved-undo-during-a-recovery'],
        '§5.6 a recovery reads by no mark the store does not hold': ['unsaved-recovery-begun-on-no-stored-mark', 'unsaved-recovery-begun-on-an-older-mark',
                                                                     'unsaved-restart-on-the-same-session-heard-earlier',
                                                                     'unsaved-recovery-begun-on-a-mark-of-more-words'],
        'INV-2 another device meanwhile': ['other-device-meanwhile'],
    },
}
ACTS = {'press', 'listen', 'end', 'undo', 'background', 'microphoneTaken', 'captureFailed', 'clock', 'recover'}


def require(condition, reason):
    if not condition:
        raise ValueError(reason)


def expand(items):
    whole = lambda value: type(value) is int
    require(isinstance(items, list) and all(whole(item) or (isinstance(item, list) and len(item) == 2 and whole(item[0]) and whole(item[1]) and item[1] > 0)
                                            for item in items), 'a sequence holds whole numbers, each alone or as [value, count]')
    return reference.expand(items)


def conforms(value, shape, where):
    kind = shape['type']
    if kind == 'object':
        require(isinstance(value, dict) and set(value) == set(shape['properties']) and set(shape['required']) <= set(value), where + ': fields differ')
        for name, inner in shape['properties'].items():
            conforms(value[name], inner, where + '.' + name)
    elif kind == 'array':
        require(isinstance(value, list) and len(value) <= shape['maxItems'], where + ': not a list within its length')
        for item in value:
            conforms(item, shape['items'], where + '[]')
    elif kind == 'number':
        require(type(value) is int and shape['integer'] and shape['min'] <= value <= shape['max'], where + ': not a whole number within its bounds')
    else:
        require(kind == 'string' and isinstance(value, str) and re.fullmatch(shape['pattern'].removeprefix('^').removesuffix('$'), value), where + ': not text of its pattern')


# What a mark is held to, and where that came from.
def mark_shape():
    registry = json.loads((CONTRACT / 'journal/sync/journal.registry.json').read_text())
    row = registry['products']['journal']['device'].get('talkTake')
    if row is None:
        return CONTRACT_MARK, 'the contract\'s shape in check.py, the registry holding no talkTake row yet'
    return row['value'], 'the registry\'s talkTake row'


# D-5 and §5.6: a page with the mark's digest, read by the mark's lengths. Answers each session's part.
def located(body, mark, shape):
    conforms(mark, shape, 'mark')
    require(mark['sessions'], 'a mark names a session')
    require(mark['pageDigest'] == digest(body), 'the mark\'s digest is not the page\'s')
    data, before = body.encode(), mark['bytesBefore']
    lengths = [session['bytesSaved'] for session in mark['sessions']]
    try:
        head, tail = data[:before].decode(), data[before:]
        require(len(data) >= before and head == head.rstrip(WHITESPACE), 'bytesBefore is not the page before the passage, trimmed')
        if not any(lengths):
            require(tail.decode().strip(WHITESPACE) == '', 'a page with no part saved holds more than its text before the take')
            return [''] * len(lengths)
        parts, cursor = [], 2 if before else 0
        require(tail[:cursor] == b'\n\n'[:cursor], 'no blank line before the passage')
        for length in lengths:
            if length and any(parts):
                require(tail[cursor:cursor + 1] == b' ', 'parts are not one space apart')
                cursor += 1
            parts.append(tail[cursor:cursor + length].decode())
            cursor += length
        require(cursor == len(tail) and all(utf8(part) == length for part, length in zip(parts, lengths)), 'the lengths do not cover the passage')
        return parts
    except UnicodeDecodeError:
        raise ValueError('a length cuts a character')


def vectors(document, pins):
    require(isinstance(document, list), 'a vector file is an array')
    names = [case.get('name') for case in document]
    require(len(set(names)) == len(names), 'vector names repeat')
    pinned = [name for clause in pins.values() for name in clause]
    require(all(pins.values()), 'a clause has no story')
    require(set(pinned) == set(names), 'clauses and stories differ: ' + ', '.join(sorted(set(pinned) ^ set(names))))
    for case in document:
        wire.fields(case, 'name input expect')
    return document


def check_pauses(document):
    for case in vectors(document, PINS['pauses.json']):
        given = case['input']
        if given.get('op') == 'PauseRule.energy':
            wire.fields(given, 'op samples')
            samples = expand(given['samples'])
            require(len(samples) == reference.SAMPLES and all(-32768 <= sample <= 32767 for sample in samples), 'a frame is 2,400 16-bit samples')
            require(case['expect'] == {'energy': reference.energy(samples)}, case['name'] + ': the energy differs from §5.2')
        else:
            require(given.get('op') == 'PauseRule.commits', 'unknown pause operation')
            wire.fields(given, 'op energies')
            energies = expand(given['energies'])
            require(all(0 <= value <= 32768 * 32768 for value in energies), 'an energy is a frame\'s')
            require(case['expect'] == {'commits': reference.commits(energies)}, case['name'] + ': the commits differ from §5.2')
    return len(document)


def check_saves(document, shape):
    for case in vectors(document, PINS['saves.json']):
        try:
            scene = case['input']
            signed_out = scene.get('anonymous') is True
            wire.fields(scene, 'action input records ids now offsetSeconds' + (' anonymous saves' if signed_out else ''))
            require(scene['action'] == 'SaveSpoken', 'unknown save action')
            given = scene['input']
            wire.fields(given, 'day body source mark whilePage typedOver')
            require(given['source'] in {'typed', 'spoken'} and (given['body'] is None or isinstance(given['body'], str)), 'a save holds a body or null, and a source')
            require((given['typedOver'] is None) == (given['body'] is None), 'words are saved without the page they were spoken over, or a mark with one')
            row = next((record for record in scene['records']['drawn'] if record['t'] == 'page' and record['id'] == given['day']), None)
            drawn = row['x']['body']['text'] if row else ''
            answers = {field: row['f'][field][0] for field in ('mood', 'energy') if row['f'][field][0] is not None} if row else {}
            if given['mark'] is not None:
                located(drawn if given['body'] is None else given['body'], given['mark'], shape)
            wire.fields(case['expect'], 'decision')
            decision = case['expect']['decision']
            if given['whilePage'] is not None and given['whilePage'] != digest(drawn):
                require(decision == {'unchanged': {'result': None}}, 'a guarded save wrote over a page that changed')
            elif given['body'] is not None and utf8(given['body']) > PAGE_MAX:
                require(decision == {'refuse': {'invalid': {'rule': 'page.body', 'path': 'body', 'reason': 'tooLong', 'max': PAGE_MAX, 'unit': 'bytes', 'measured': utf8(given['body'])}}}, 'a page over the limit')
            else:
                wire.fields(decision, 'write')
                wire.fields(decision['write'], 'gesture result')
                gesture = decision['write']['gesture']
                saves = [save['gestureId'] for save in scene['saves'] if save['day'] == given['day']] if signed_out and given['body'] is not None else []
                wire.fields(gesture, 'changes atomic hold guards retire cmd predict local' + (' supersede' if saves else ''))
                require(gesture['local'] == [{'key': 'talkTake', 'value': given['mark']}], 'the mark is not written with the save')
                require(gesture['cmd'] is None and gesture['predict'] == [] and gesture.get('supersede', []) == saves, 'the save runs a command, or takes the place of another day\'s')
                pages = [change for change in gesture['changes'] if change['t'] == 'page']
                over = given['typedOver']
                if given['body'] is None or given['body'] == over['body']:
                    require(gesture['changes'] == [], 'the mark alone wrote more than the mark')
                else:
                    joins = signed_out and drawn != over['body']
                    require(not joins or over['body'] == '', 'words that join the page drawn were spoken over none')
                    said = f"{drawn}\n\n{given['body']}" if joins else given['body']
                    text = {'body': {'text': said, 'from': '' if signed_out else over['body']}} if said or not signed_out else None
                    require([(change['id'], change.get('x')) for change in pages] == [(given['day'], text)], 'the save writes another page, or names another it was spoken over')
                    fields = dict(pages[0].get('f', {}))
                    require(fields.pop('source', 'typed' if signed_out else over['source']) == given['source'], 'the save writes another source')
                    require(fields == (answers if signed_out else {}), 'the save writes an answer the day does not hold, or drops one')
        except (KeyError, IndexError, TypeError) as error:
            raise ValueError(case['name'] + ': malformed scene') from error
        except ValueError as error:
            raise ValueError(case['name'] + ': ' + str(error)) from error
    return len(document)


# A session's last message, held to the fixtures: the key of the `liveTerminals` entry it equals but for its words,
# or null for a first message that refuses.
def last_message(message, first, fixtures):
    for key, fixture in fixtures['liveTerminals'].items():
        if dict(fixture, text=message.get('text')) == message:
            return key
    require(first and message.get('text') == '', 'a last message the live fixtures do not hold')
    require(message.get('code') in fixtures['liveFirstFailures'], 'a first failure the live fixtures do not hold')
    require(message == fixtures['liveFirstFailures'][message['code']], 'a first failure differs from its fixture')
    return None


# One story: its script is held to the wire, each mark it writes to the registry and to its page, and every output
# it states to the reference.
def check_take(story, shape, fixtures, played):
    wire.fields(story, 'format name given steps end recovered')
    require(story['format'] == 'journal-take/v1', 'unknown story format')
    given, steps = story['given'], story['steps']
    wire.fields(given, 'offsetSeconds page mark callIds')
    require(all(re.fullmatch(r'([A-Z])\1{21}', call) for call in given['callIds']), 'a made-up callId is one letter 22 times')
    require(steps and next(iter(steps[0]['in'])) in {'press', 'listen', 'recover'}, 'a story begins with a press or a recovery')
    refusals = {entry['body']['code'] for entry in fixtures['refusals']}
    require({'conflict', 'result_gone', 'call_unknown'} <= refusals, 'the wire no longer refuses a result so')
    started, clock, mark = set(), steps[0]['at'], given['mark']
    for step in steps:
        wire.fields(step, 'at in out')
        wire.fields(step['out'], 'phase do send page saved mark wakeAt')
        require(type(step['at']) is int and step['at'] >= clock and isinstance(step['in'], dict) and len(step['in']) == 1, 'a step is one input, no earlier than the last')
        (name, value), = step['in'].items()
        clock = step['at']
        if name in ACTS:
            require(value is True, 'an act is true')
        elif name == 'frames':
            levels = expand(value)
            require(all(0 <= level <= 32768 * 32768 for level in levels), 'an energy is a frame\'s')
            clock += reference.FRAME * max(0, len(levels) - 1)
        elif name == 'heard':
            wire.fields(value, 'callId message')
            call, message = value['callId'], value['message']
            if message['type'] in {'started', 'text', 'turn'}:
                wire.live_event(message)
                require(message['type'] != 'started' or message == dict(fixtures['liveEvents'][0], callId=call), 'a `started` differs from its fixture')
            else:
                played.add(last_message(message, call not in started, fixtures))
            started |= {call} if message['type'] == 'started' else set()
        elif name == 'checked':
            require(type(value) is bool, 'a check of a quick open passed or not')
        elif name in {'lost', 'unreadable'}:
            wire.fields(value, 'callId')
        elif name == 'unopened':
            wire.fields(value, 'callId code')
            require(value['code'] in refusals | DOOR_CODES, 'a door\'s code is the wire\'s or `offline`')
        elif name == 'result' and set(value) == {'callId', 'message'}:
            played.add(last_message(value['message'], False, fixtures))
        elif name == 'result':
            require(value in ({'callId': value['callId'], 'unread': True}, {'callId': value['callId'], 'code': value.get('code')})
                    and value.get('code') in {None, 'conflict', 'result_gone', 'call_unknown'}, 'an answer the result door does not give')
        elif name == 'zone':
            require(type(value) is int and abs(value) <= 14 * 3600, 'a zone\'s offset is whole seconds within fourteen hours')
        elif name == 'unsaved':
            wire.fields(value, 'page mark')
            page = value['page']
            require(page is None or (set(page) == {'body', 'source'} and page['source'] in {'typed', 'spoken'}), 'an unsaved page is a page or null')
            if value['mark'] is not None:
                conforms(value['mark'], shape, 'unsaved.mark')
            require(step['out']['saved'] == page and step['out']['mark'] == value['mark'], 'an unsaved step shows the store as it says')
        else:
            require(name == 'changed' and (value is None or (set(value) == {'body', 'source'} and value['source'] in {'typed', 'spoken'})), 'unknown input')
        written, mark = step['out']['mark'] not in (None, mark), step['out']['mark']
        if written:
            # The page as the device reads it: one that holds no text is no page.
            body = step['out']['saved']['body'] if step['out']['saved'] else ''
            located(body if body.strip(WHITESPACE) else '', mark, shape)
    outs, end, recovered, unminted = reference.play(copy.deepcopy(story))
    require(not unminted, 'a story gives a callId no take mints')
    for index, (step, out) in enumerate(zip(steps, outs)):
        differing = [key for key in out if step['out'][key] != out[key]]
        require(not differing, f'step {index}: {", ".join(differing)} differ from the reference')
    require(story['end'] == end and story['recovered'] == recovered, 'the end or the recovery\'s differs from the reference')
    return len(steps)


def check_takes(documents, shape):
    fixtures = json.loads((CONTRACT / 'ai' / 'wire' / 'fixtures.json').read_text())
    pinned = [name for clause in PINS['takes'].values() for name in clause]
    require(all(PINS['takes'].values()) and len(set(pinned)) == len(pinned), 'a clause has no story, or a story two clauses')
    require({f'takes/{name}.json' for name in pinned} == set(documents), 'clauses and stories differ: ' + ', '.join(sorted({f'takes/{name}.json' for name in pinned} ^ set(documents))))
    played, steps = set(), 0
    for path, story in documents.items():
        try:
            require(path == f'takes/{story.get("name")}.json', 'a story is named for its file')
            steps += check_take(story, shape, fixtures, played)
        except (KeyError, IndexError, TypeError) as error:
            raise ValueError(path + ': malformed story') from error
        except ValueError as error:
            raise ValueError(path + ': ' + str(error)) from error
    played.discard(None)
    require(played | set(NOT_PLAYED) == set(fixtures['liveTerminals']) and not played & set(NOT_PLAYED), 'last messages played and the live fixtures differ: ' + ', '.join(sorted((played | set(NOT_PLAYED)) ^ set(fixtures['liveTerminals']))))
    return len(documents), steps


def check(documents):
    takes = {path: story for path, story in documents.items() if path.startswith('takes/')}
    require(set(documents) - set(takes) == {'pauses.json', 'saves.json'}, 'story files differ: ' + ', '.join(sorted(set(documents) - set(takes))))
    shape, source = mark_shape()
    stories, steps = check_takes(takes, shape)
    return {'pause cases': check_pauses(documents['pauses.json']), 'save scenes': check_saves(documents['saves.json'], shape),
            'take stories': stories, 'steps': steps}, source


def negative_probes(documents, reasons=None):
    def story(docs, name):
        return docs[f'takes/{name}.json']

    def out(docs, name, index):
        return story(docs, name)['steps'][index]['out']

    def scene(docs, name):
        return next(case for case in docs['saves.json'] if case['name'] == name)

    def rewritten(output, body, saved=None):
        output['saved']['body'] = body
        output['mark'].update(pageDigest=digest(body))
        if saved is not None:
            output['mark']['sessions'][0].update(bytesSaved=saved)

    def each(docs, name, change):
        for step in story(docs, name)['steps']:
            change(step['out'])

    first, bridge = 'the first settled turn saves the page as spoken with its mark', 'a bridge adds its session to the mark alone'
    river, water, rivet = 'Up early.\n\nWalked to the river.', 'Up early.\n\nWalked to the river. Cold water.', 'Up early.\n\nWalked to the rivet. Cold water.'
    probes = {
        'a commit one frame late': lambda docs: next(case for case in docs['pauses.json'] if case['expect'] == {'commits': [27]})['expect'].update(commits=[28]),
        'an energy rounded up': lambda docs: docs['pauses.json'][2]['expect'].update(energy=1),
        'a frame one sample short': lambda docs: docs['pauses.json'][0]['input'].update(samples=[[0, 2399]]),
        'an unknown pause operation': lambda docs: docs['pauses.json'][0]['input'].update(op='PauseRule.floor'),
        'a pause case no clause names': lambda docs: docs['pauses.json'].append(dict(copy.deepcopy(docs['pauses.json'][0]), name='unpinned')),
        'a repeated pause case': lambda docs: docs['pauses.json'].append(copy.deepcopy(docs['pauses.json'][0])),
        'a scene\'s mark with another page\'s digest': lambda docs: scene(docs, first)['input']['input']['mark'].update(pageDigest='0' * 16),
        'a scene\'s mark one byte long': lambda docs: scene(docs, first)['input']['input']['mark']['sessions'][0].update(bytesSaved=21),
        'a scene\'s mark with a fifth session': lambda docs: scene(docs, bridge)['input']['input']['mark']['sessions'].extend([scene(docs, bridge)['input']['input']['mark']['sessions'][1]] * 3),
        'a scene\'s mark with a field the row does not hold': lambda docs: scene(docs, 'the press writes the mark alone')['input']['input']['mark'].update(seat='bound'),
        'a save that drops the mark': lambda docs: scene(docs, 'the last save writes the page and clears the mark')['expect']['decision']['write']['gesture']['local'].pop(),
        'a guarded save that writes over a changed page': lambda docs: scene(docs, 'a guarded save changes nothing once the page has changed')['expect'].update(
            decision=scene(docs, 'a guarded save writes while the page has the digest')['expect']['decision']),
        'a clear of the mark that a changed page stops': lambda docs: scene(docs, 'the mark is cleared on a page that has changed')['expect'].update(decision={'unchanged': {'result': None}}),
        'words sent with a page they were not spoken over': lambda docs: scene(docs, 'words spoken over a page are sent with it, whatever has come since')
            ['expect']['decision']['write']['gesture']['changes'][0]['x']['body'].update({'from': 'Account words.'}),
        'an Undo that takes an answer back': lambda docs: scene(docs, 'Undo on a day that held an answer and no words leaves the answer')
            ['expect']['decision']['write']['gesture']['changes'][0]['f'].update(mood=None),
        'words spoken signed out that drop the page drawn': lambda docs: scene(docs, 'signed out, words spoken over a page join the one the device draws')
            ['expect']['decision']['write']['gesture']['changes'][0]['x']['body'].update(text='Walked to the river.'),
        'words saved without the page they were spoken over': lambda docs: scene(docs, first)['input']['input'].update(typedOver=None),
        'a save after midnight that writes nothing': lambda docs: scene(docs, 'words saved after midnight stand on the day they were spoken')['expect'].update(decision={'unchanged': {'result': None}}),
        'a save signed out beside the day\'s earlier one': lambda docs: scene(docs, 'signed out, a take writes the day whole in the place of its earlier save, with the mark')
            ['expect']['decision']['write']['gesture'].pop('supersede'),
        'a mark written with no session': lambda docs: out(docs, 'open-and-end', 0)['mark'].update(sessions=[]),
        'a mark written for a text delta': lambda docs: out(docs, 'open-and-end', 3)['mark']['sessions'][0].update(heardAt=story(docs, 'open-and-end')['steps'][3]['at']),
        'a heardAt that is not the session\'s last message': lambda docs: out(docs, 'bridge-lost', -1)['mark']['sessions'][0].update(heardAt=story(docs, 'bridge-lost')['steps'][-4]['at']),
        'a commit one frame early': lambda docs: out(docs, 'open-and-end', 2).update(send=[{'audio': [1, 28]}, {'type': 'commit'}, {'audio': [29, 29]}]),
        'a context frame': lambda docs: out(docs, 'open-and-end', 2)['send'].insert(0, {'type': 'context', 'keywords': ['river']}),
        'audio after `end`': lambda docs: out(docs, 'end-background', -2).update(send=[{'audio': [35, 37]}]),
        'a last message the fixtures do not hold': lambda docs: story(docs, 'cut-idle')['steps'][-1]['in']['heard']['message'].update(code='tired'),
        'a first failure with a charge': lambda docs: story(docs, 'bridge-concurrency-retry')['steps'][9]['in']['heard']['message'].update(charged='0'),
        'a clause left with no story': lambda docs: docs.pop('takes/cut-idle.json'),
        'a recovery that closes a connection': lambda docs: out(docs, 'recover-result-replaces', 0)['do'].insert(0, {'close': 'A' * 22}),
        'a recovery that reads a session past RECOVER_FOR': lambda docs: out(docs, 'recover-expired', 0)['do'].insert(0, {'read': 'A' * 22}),
        'an end with another cause': lambda docs: story(docs, 'end-background')['end'].update(cause='person'),
        'an end that counts a bridge it did not make': lambda docs: story(docs, 'open-and-end')['end'].update(bridges=1),
        'an end that counts a commit it did not send': lambda docs: story(docs, 'turn-forced')['end'].update(commits=1),
        'a save past the page\'s limit': lambda docs: out(docs, 'page-full', 3)['saved'].update(body=out(docs, 'page-full', 3)['saved']['body'] + ' c'),
        'a page changed by another hand that moves the mark': lambda docs: out(docs, 'other-device-meanwhile', 5).update(mark=None),
        'a session opened twice': lambda docs: out(docs, 'bridge-lost', 7)['do'].insert(0, {'open': 'A' * 22}),
        'a callId that is not made up': lambda docs: story(docs, 'open-and-end')['given'].update(callIds=['abcdefghijklmnopqrstuv']),
        'Undo that leaves the page spoken': lambda docs: out(docs, 'end-undo', 7)['saved'].update(source='spoken'),
        'a mark that outlives a finished recovery': lambda docs: out(docs, 'recover-unknown-keeps', -1).update(mark=out(docs, 'recover-unknown-keeps', 0)['mark']),
        'a press that leaves the standing mark': lambda docs: out(docs, 'press-with-mark-standing', 0).update(mark=story(docs, 'press-with-mark-standing')['given']['mark']),
        'a recovery that writes after a press': lambda docs: out(docs, 'press-during-recovery', -1)['saved'].update(body=water),
        'a door left open past OPEN_WAIT': lambda docs: out(docs, 'open-no-started', -1).update(phase='connecting'),
        'kept audio sent from the background': lambda docs: out(docs, 'bridge-background', -1).update(send=[{'audio': [35, 44]}, {'type': 'end'}]),
        'a recovery begun inside a take\'s end wait': lambda docs: out(docs, 'end-foreground-returns', 6).update(phase='recovering', do=[{'read': 'A' * 22}]),
        'a press that opens a take while one is ending': lambda docs: out(docs, 'press-while-ending', 6).update(phase='connecting'),
        'a lost session\'s result that names the end\'s code': lambda docs: story(docs, 'bridge-result-replaces')['end'].update(code='went_away'),
        'an end inside a bridge that takes the bridge\'s cause': lambda docs: story(docs, 'bridge-ended-then-wait')['end'].update(cause='bridge'),
        'a refused press that ends a recovery': lambda docs: out(docs, 'press-refused-with-mark-standing', 1).update(phase='ended', mark=None, wakeAt=None),
        'Undo guarded by a recovery from before the take': lambda docs: out(docs, 'undo-after-press-over-recovery', -1).update(
            saved=copy.deepcopy(out(docs, 'undo-after-press-over-recovery', -2)['saved']), page=copy.deepcopy(out(docs, 'undo-after-press-over-recovery', -2)['page'])),
        'a turn of whitespace that leaves two spaces': lambda docs: rewritten(out(docs, 'turn-whitespace-alone', -1), 'Up early.\n\n  Tea first.', 12),
        'an `ended` placed at the end wait\'s deadline': lambda docs: out(docs, 'end-ended-at-deadline', 8).update(mark=None),
        'Undo that leaves a recovery reading': lambda docs: out(docs, 'undo-during-recovery', -2).update(phase='recovering'),
        # The reviewer's mutations of 2026-11-28, under the names its run gave them.
        'bridge_frames_resent': lambda docs: out(docs, 'bridge-lost', 10).update(send=[{'audio': [30, 63]}, {'type': 'commit'}]),
        'bridge_lost_result_ignored': lambda docs: out(docs, 'bridge-result-replaces', 11).update(
            {key: copy.deepcopy(out(docs, 'bridge-result-replaces', 10)[key]) for key in ('saved', 'mark', 'page')}),
        'close_missing_at_deadline': lambda docs: out(docs, 'end-no-ended', -1).update(do=[]),
        'digest_of_press_page_kept': lambda docs: each(docs, 'open-and-end', lambda output: output['mark'] and output['mark'].update(pageDigest=out(docs, 'open-and-end', 0)['mark']['pageDigest'])),
        'digest_of_trimmed_page': lambda docs: each(docs, 'open-and-end', lambda output: output['mark'] and output['mark']['sessions'][0]['bytesSaved'] == 0 and output['mark'].update(pageDigest=digest('Up early.'))),
        'end_code_dropped': lambda docs: story(docs, 'cut-idle')['end'].update(code=None),
        'frame_sent_twice': lambda docs: out(docs, 'open-and-end', 6)['send'][0].update(audio=[29, 47]),
        'heard_wrong': lambda docs: story(docs, 'end-no-ended')['end'].update(heard=True),
        'kept_frames_dropped': lambda docs: out(docs, 'bridge-lost', 10).update(send=[]),
        'len_off_by_one': lambda docs: out(docs, 'open-and-end', 5)['mark']['sessions'][0].update(bytesSaved=21),
        'mark_cleared_while_unanswered': lambda docs: out(docs, 'end-no-ended', -1).update(mark=None),
        'mark_not_cleared_consistent': lambda docs: out(docs, 'open-and-end', -1).update(mark={
            'day': '2026-10-01', 'bytesBefore': 9, 'pageDigest': digest(out(docs, 'open-and-end', -1)['saved']['body']),
            'sessions': [{'callId': 'A' * 22, 'bytesSaved': utf8(out(docs, 'open-and-end', -1)['saved']['body']) - 11, 'heardAt': story(docs, 'open-and-end')['steps'][-1]['at']}]}),
        'mic_closed_late': lambda docs: (out(docs, 'end-background', 6).update(do=[]), out(docs, 'end-background', 8).update(do=[{'microphone': 'closed'}])),
        'nel_trimmed': lambda docs: (rewritten(out(docs, 'page-trailing-whitespace', -1), river), out(docs, 'page-trailing-whitespace', -1)['page'].update(text=river),
                                     out(docs, 'page-trailing-whitespace', -1)['mark'].update(bytesBefore=9)),
        'other_device_kept_out': lambda docs: out(docs, 'other-device-meanwhile', -1).update(
            {key: copy.deepcopy(out(docs, 'other-device-meanwhile', -2)[key]) for key in ('saved', 'mark')}),
        'page_carried_next_day': lambda docs: out(docs, 'end-before-day-end', -1).update(mark=out(docs, 'end-before-day-end', -2)['mark']),
        'phase_ending_forever': lambda docs: out(docs, 'end-no-ended', -1).update(phase='ending'),
        'read_missing_at_loss': lambda docs: out(docs, 'bridge-lost', 7).update(do=[order for order in out(docs, 'bridge-lost', 7)['do'] if 'read' not in order]),
        'recovered_answered_off': lambda docs: story(docs, 'recover-two-sessions')['recovered'].update(answered=2),
        'recovery_reads_answered_session_skipped': lambda docs: out(docs, 'bridge-ended-meanwhile', 13).update(do=[{'read': 'A' * 22}]),
        'recovery_writes_without_digest': lambda docs: out(docs, 'recover-page-changed', -1).update(saved={'body': water, 'source': 'spoken'}),
        'recovery_writes_without_digest_consistent': lambda docs: out(docs, 'recover-page-changed', -1).update(
            saved={'body': water, 'source': 'spoken'}, page={'text': water, 'unsettled': []}),
        'retry_at_wait_end': lambda docs: out(docs, 'bridge-retry-past-wait', -1).update(do=[{'microphone': 'closed'}, {'open': 'B' * 22}]),
        'same_length_edit_overwritten': lambda docs: out(docs, 'recover-same-length-edit', -1).update(
            saved={'body': rivet, 'source': 'spoken'}, page={'text': rivet, 'unsettled': []}),
        'save_while_passage_empty': lambda docs: (out(docs, 'turn-empty', 3).update(saved={'body': 'Up early.', 'source': 'spoken'}),
                                                  out(docs, 'turn-empty', 3)['mark'].update(pageDigest=digest('Up early.'))),
        'save_while_passage_empty_consistent': lambda docs: [(out(docs, 'turn-empty', index).update(saved={'body': 'Up early.', 'source': 'spoken'}),
                                                              out(docs, 'turn-empty', index)['mark'].update(pageDigest=digest('Up early.'))) for index in (3, 4, 5)],
        'saved_source_typed': lambda docs: out(docs, 'open-and-end', 5)['saved'].update(source='typed'),
        'shown_after_end_unsettled': lambda docs: out(docs, 'end-no-ended', -1)['page'].update(unsettled=[[32, 42]]),
        'shown_one_line_feed': lambda docs: out(docs, 'open-and-end', 3).update(page={'text': 'Up early.\nWalked to', 'unsettled': [[10, 19]]}),
        'trailing_ws_kept': lambda docs: (rewritten(out(docs, 'page-trailing-whitespace', -1), story(docs, 'page-trailing-whitespace')['given']['page']['body'] + '\n\nWalked to the river.'),
                                          out(docs, 'page-trailing-whitespace', -1)['page'].update(text=out(docs, 'page-trailing-whitespace', -1)['saved']['body']),
                                          out(docs, 'page-trailing-whitespace', -1)['mark'].update(bytesBefore=utf8(story(docs, 'page-trailing-whitespace')['given']['page']['body']))),
        'turn_dropped': lambda docs: rewritten(out(docs, 'turn-unseen', -1), 'Up early.\n\nTea first.', 10),
        'turns_in_arrival_order': lambda docs: rewritten(out(docs, 'turn-out-of-order', -1), 'Up early.\n\nTea first. Rain all morning.'),
        'undo_after_typing_writes': lambda docs: out(docs, 'end-undo-after-typing', -1).update(
            saved=copy.deepcopy(story(docs, 'end-undo-after-typing')['given']['page']), page={'text': story(docs, 'end-undo-after-typing')['given']['page']['body'], 'unsettled': []}),
        'unsettled_astral_counted_once': lambda docs: out(docs, 'multibyte', 3)['page']['unsettled'][0].__setitem__(1, out(docs, 'multibyte', 3)['page']['unsettled'][0][1] - 1),
        'unsettled_lost_at_end': lambda docs: (rewritten(out(docs, 'end-no-ended', -1), river, 20), out(docs, 'end-no-ended', -1)['page'].update(text=river)),
        'unsettled_missing': lambda docs: out(docs, 'open-and-end', 7)['page'].update(unsettled=[]),
        'unsettled_off_by_one': lambda docs: out(docs, 'multibyte', 5)['page']['unsettled'][0].__setitem__(1, out(docs, 'multibyte', 5)['page']['unsettled'][0][1] - 1),
        'wake_end_wait_ignores_midnight': lambda docs: each(docs, 'end-before-day-end', lambda output: output['wakeAt'] == 1790906395000 and output.update(wakeAt=1790906395001)),
        'wake_second_late': lambda docs: out(docs, 'open-and-end', 8).update(wakeAt=out(docs, 'open-and-end', 8)['wakeAt'] + 1000),
        # The rulings of 2026-11-29 on the Swift domain's review.
        'a press that opens no take withdraws Undo': lambda docs: out(docs, 'undo-after-refused-press', -1).update(
            {key: copy.deepcopy(out(docs, 'undo-after-refused-press', -2)[key]) for key in ('saved', 'page')}),
        'Undo offered by a take that wrote nothing': lambda docs: out(docs, 'undo-after-refused-take', -1).update(saved=None),
        'a recover that starts a running recovery over': lambda docs: out(docs, 'recover-during-recovery', 2).update(do=[{'read': 'A' * 22}, {'read': 'B' * 22}]),
        'a read listed twice': lambda docs: out(docs, 'recover-at-a-due-poll', 2)['do'].append({'read': 'A' * 22}),
        'an open and a close of one callId both listed': lambda docs: out(docs, 'bridge-retry-and-background-one-step', -1)['do'].extend([{'close': 'B' * 22}, {'open': 'B' * 22}]),
        'the close of a take a press replaced dropped': lambda docs: out(docs, 'press-in-the-step-its-wait-ends', 1).update(do=[{'open': 'B' * 22}]),
        'a frame numbered while the microphone is closed': lambda docs: out(docs, 'frames-while-closed', 3).update(send=[{'audio': [4, 32]}, {'type': 'commit'}]),
        'no deadline at an empty run of frames': lambda docs: out(docs, 'frames-empty-at-the-limit', -1).update(
            {key: copy.deepcopy(out(docs, 'frames-empty-at-the-limit', -2)[key]) for key in ('phase', 'wakeAt')}, do=[], send=[]),
        'a mark that does not fit read into its page': lambda docs: out(docs, 'recover-mark-past-the-page', 0).update(
            phase='recovering', do=[{'read': 'A' * 22}], mark=story(docs, 'recover-mark-past-the-page')['given']['mark']),
        'a page of whitespace read as text': lambda docs: out(docs, 'page-whitespace-alone', 0)['mark'].update(pageDigest=digest(' \n')),
        # The rulings of 2026-11-29 on what the screen and the driver need.
        'a turn the store lacks shown settled': lambda docs: out(docs, 'unsaved-turn-then-next-turn', 6)['page'].update(unsettled=[]),
        'an unsaved step that shows another store': lambda docs: out(docs, 'unsaved-turn-then-next-turn', 6).update(
            saved=copy.deepcopy(out(docs, 'unsaved-turn-then-next-turn', 5)['saved'])),
        'an Undo refused by another hand offered again': lambda docs: out(docs, 'undo-refused-by-another-hand', -1).update(
            saved={'body': 'Up early.\n', 'source': 'typed'}, page={'text': 'Up early.\n', 'unsettled': []}),
        'an Undo whose write failed not offered again': lambda docs: out(docs, 'undo-not-saved-then-again', -1).update(
            {key: copy.deepcopy(out(docs, 'undo-not-saved-then-again', -2)[key]) for key in ('saved', 'page')}),
        'a recovery that keeps the mark of a write the store did not take': lambda docs: out(docs, 'unsaved-recovery-write', 2).update(
            mark=copy.deepcopy(out(docs, 'unsaved-recovery-write', 1)['mark'])),
        'a mark that stops short of its page read': lambda docs: out(docs, 'recover-mark-that-stops-short', 0).update(
            phase='recovering', do=[{'read': 'A' * 22}, {'read': 'B' * 22}], mark=story(docs, 'recover-mark-that-stops-short')['given']['mark']),
        'Undo offered over the page the take found': lambda docs: out(docs, 'undo-after-the-passage-emptied', 6).update(mark=None),
        'a late wake that does not reach the end wait': lambda docs: out(docs, 'end-wait-past-a-late-wake', -1).update(
            phase='ending', do=[{'microphone': 'closed'}]),
        # The fix pass of 2026-11-29 on what the store's word takes back.
        'an Undo a press withdrew returned by the store\'s word': lambda docs: out(docs, 'unsaved-press-keeps-undo-withdrawn', 9).update(
            saved={'body': 'Up early.\n', 'source': 'typed'}),
        'an Undo guarded on the page before the save that landed': lambda docs: out(docs, 'unsaved-only-the-end-waits-save-landed', -1).update(
            {key: copy.deepcopy(out(docs, 'unsaved-only-the-end-waits-save-landed', -2)[key]) for key in ('saved', 'mark', 'page')}),
        'an Undo guarded on the page before the write that landed': lambda docs: out(docs, 'unsaved-only-a-recoverys-write-landed', -1).update(
            {key: copy.deepcopy(out(docs, 'unsaved-only-a-recoverys-write-landed', -2)[key]) for key in ('saved', 'mark', 'page')}),
        'a recovery that reads by a mark the store never held': lambda docs: out(docs, 'unsaved-recovery-begun-on-no-stored-mark', 6).update(
            phase='recovering', wakeAt=story(docs, 'unsaved-recovery-begun-on-no-stored-mark')['steps'][5]['out']['wakeAt']),
        'an answer not written read no more': lambda docs: out(docs, 'unsaved-last-answer-is-read-again', 3).update(do=[]),
        'a recovery an unwritten Undo had ended left ended': lambda docs: out(docs, 'unsaved-undo-during-a-recovery', 11).update(phase='recovered', wakeAt=None),
        'an Undo moved by a restart on an older take\'s mark': lambda docs: out(docs, 'unsaved-restart-on-an-older-mark-moves-no-undo', -1).update(
            saved={'body': 'Up early.\n', 'source': 'typed'}),
        'a take that saved no page keeps a head the store never held': lambda docs: out(docs, 'unsaved-press-takes-its-head-from-the-stored-page', 9)['page'].update(
            text=out(docs, 'unsaved-press-takes-its-head-from-the-stored-page', 8)['page']['text']),
        'a restart that reads again a session in flight': lambda docs: out(docs, 'unsaved-restart-on-the-same-session-heard-earlier', 6).update(
            do=[{'read': 'A' * 22}]),
        # A take keeps to its day.
        'a save a wake past the margin orders in the next day': lambda docs: out(docs, 'end-wait-later-than-the-margin', -1).update(
            saved={'body': 'Up early.\n\nLate walk', 'source': 'spoken'}),
        'a zone into the next day waited out': lambda docs: out(docs, 'zone-leaves-the-takes-day-while-listening', -1).update(
            phase='ending', do=[{'microphone': 'closed'}]),
        'an Undo in the next day that writes': lambda docs: out(docs, 'undo-not-offered-in-the-next-day', -1).update(
            saved={'body': 'Up early.\n', 'source': 'typed'}),
        # A quick open keeps what it captures until `started`.
        'kept audio sent before `started`': lambda docs: out(docs, 'quick-open-and-end', 1).update(send=[{'audio': [1, 13]}]),
        'kept audio dropped at `started`': lambda docs: out(docs, 'quick-open-and-end', 4).update(send=[]),
        'a quick open that opens the microphone again at `started`': lambda docs: out(docs, 'quick-open-and-end', 4).update(do=[{'microphone': 'open'}]),
        'a quick open\'s wait counted from its check': lambda docs: out(docs, 'quick-no-started', 2).update(wakeAt=story(docs, 'quick-no-started')['steps'][2]['at'] + reference.BRIDGE_WAIT),
        'a quick open that waits OPEN_WAIT, past what the service reads ahead': lambda docs: out(docs, 'quick-no-started', 0).update(
            wakeAt=story(docs, 'quick-no-started')['steps'][0]['at'] + reference.OPEN_WAIT),
        'a lifted take\'s dropped speech told as the person\'s end': lambda docs: story(docs, 'quick-lift-then-failed')['end'].update(cause='person'),
        'kept audio sent after a refusal': lambda docs: out(docs, 'quick-refused-by-the-check', 2).update(send=[{'audio': [1, 22]}]),
        'kept speech dropped at a lift': lambda docs: out(docs, 'quick-hold-lifted-before-the-check', 4).update(send=[{'type': 'end'}]),
        'a session opened for kept audio with no speech': lambda docs: out(docs, 'quick-ended-before-the-check-without-speech', 3).update(
            phase='connecting', do=[{'open': 'A' * 22}]),
        'a callId given that no take mints': lambda docs: story(docs, 'quick-refused-by-the-check')['given'].update(callIds=['A' * 22]),
        'a check answered after the take ended': lambda docs: out(docs, 'quick-microphone-not-opened', 2).update(phase='connecting'),
        'a quick open that ends a recovery before its check': lambda docs: out(docs, 'quick-refused-over-a-recovery', -1).update(
            {key: copy.deepcopy(out(docs, 'quick-refused-over-a-recovery', -2)[key]) for key in ('saved', 'mark', 'page')}),
        'a quick open that withdraws Undo before its check': lambda docs: out(docs, 'undo-after-a-quick-open-that-opened-nothing', -1).update(
            {key: copy.deepcopy(out(docs, 'undo-after-a-quick-open-that-opened-nothing', -2)[key]) for key in ('saved', 'page')}),
    }
    for name, mutate in probes.items():
        invalid = copy.deepcopy(documents)
        mutate(invalid)
        try:
            check(invalid)
        except ValueError as refusal:
            if reasons is not None:
                reasons.append(f'{name}: {refusal}')
            continue
        raise ValueError(f'checker accepted {name}')
    return len(probes)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--self-test', action='store_true')
    parser.parse_args()
    documents = {str(path.relative_to(ROOT)): json.loads(path.read_text()) for path in sorted(ROOT.rglob('*.json'))}
    counts, source = check(documents)
    probes = negative_probes(documents)
    print('Talk stories verified: ' + ', '.join(f'{count} {kind}' for kind, count in counts.items()) + f'; {probes} negative probes rejected; marks held to {source}')


if __name__ == '__main__':
    main()
