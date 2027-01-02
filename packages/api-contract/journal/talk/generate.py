#!/usr/bin/env python3
# Declarative story authoring: every expectation below is stated by hand from docs/foundation/journal-talk.md.
# The helpers measure, join and copy; none decides what a take does. No implementation is imported or run.
import argparse
import copy
import hashlib
import json
from pathlib import Path

ROOT = Path(__file__).parent
WIRE = json.loads((ROOT.parent.parent / 'ai' / 'wire' / 'fixtures.json').read_text())
SPEECH, QUIET = 1000000, 0
DAY, NOON = '2026-10-01', 1790856000000
A, B, C, D = ('A' * 22, 'B' * 22, 'C' * 22, 'D' * 22)
# ECMAScript's WhiteSpace and LineTerminator, as the journal corpus trims: U+0085 is content.
WHITESPACE = '\t\n\v\f\r \u00a0\u1680\u2000\u2001\u2002\u2003\u2004\u2005\u2006\u2007\u2008\u2009\u200a\u2028\u2029\u202f\u205f\u3000\ufeff'


def utf8(text):
    return len(text.encode())


def utf16(text):
    return len(text.encode('utf-16-le')) // 2


def digest(text):
    return hashlib.sha256(text.encode()).hexdigest()[:16]


def head_of(text):
    return text.rstrip(WHITESPACE)


# A page that holds no text is read as no page: its text is empty.
def text_of(body):
    return body if body and body.strip(WHITESPACE) else ''


# The page's text with these parts as its passage (§5.3): untouched while no part holds text.
def placed(before, parts):
    texts = [part for part in parts if part]
    if not texts: return before
    head = head_of(before)
    return (head + '\n\n' if head else '') + ' '.join(texts)


def mark_of(before, parts, heard, calls=(A, B, C, D), stored=None):
    return {'day': DAY, 'bytesBefore': utf8(head_of(before)), 'pageDigest': digest(placed(before, parts) if stored is None else stored),
            'sessions': [{'callId': call, 'bytesSaved': utf8(part), 'heardAt': at} for call, part, at in zip(calls, list(parts) + [''] * len(heard), heard)]}


def pause_cases():
    def energy(name, samples, value):
        return {'name': name, 'input': {'op': 'PauseRule.energy', 'samples': samples}, 'expect': {'energy': value}}

    def commits(name, energies, frames):
        return {'name': name, 'input': {'op': 'PauseRule.commits', 'energies': energies}, 'expect': {'commits': frames}}

    return [
        energy('a frame of silence has no energy', [[0, 2400]], 0),
        energy('a full-scale frame has an energy of 1,073,741,824', [[-32768, 2400]], 1073741824),
        energy('a sum of squares of 2,399 rounds down to nothing', [[1, 2399], 0], 0),
        energy('a sum of squares of 2,400 is an energy of one', [[1, 1200], [-1, 1200]], 1),
        energy('a frame of amplitude 103 stays under SPEECH_MIN', [[103, 1200], [-103, 1200]], 10609),
        energy('a frame of amplitude 104 passes SPEECH_MIN', [[104, 1200], [-104, 1200]], 10816),
        commits('an empty sequence sends nothing', [], []),
        commits('a sequence shorter than a block sends nothing', [[SPEECH, 5]], []),
        commits('seven quiet frames after ten of speech send one commit', [[QUIET, 10], [SPEECH, 10], [QUIET, 7]], [27]),
        commits('six quiet frames send nothing', [[QUIET, 10], [SPEECH, 10], [QUIET, 6]], []),
        commits('nine speech frames and a pause send nothing', [[QUIET, 10], [SPEECH, 9], [QUIET, 7]], []),
        commits('before one whole block the floor is zero', [[20000, 9], 0, 200000, [QUIET, 7]], [18]),
        commits('a frame is judged against the blocks complete before it', [[20000, 10], [QUIET, 7]], [17]),
        commits('an energy of 10,736 is not speech', [[QUIET, 10], [10736, 10], [QUIET, 7]], []),
        commits('an energy of 10,737 is speech', [[QUIET, 10], [10737, 10], [QUIET, 7]], [27]),
        commits('ten times the floor is speech', [[2000, 10], [20000, 10], [QUIET, 7]], [27]),
        commits('one less than ten times the floor is not speech', [[2000, 10], [19999, 10], [QUIET, 7]], []),
        commits('a block\'s energy rounds down', [[2000, 9], 2009, [20000, 10], [QUIET, 7]], [27]),
        commits('the floor is the lowest of the whole blocks', [[5000, 10], [2000, 10], [9000, 10], [20000, 10], [QUIET, 7]], [47]),
        commits('ten blocks back a block still holds the floor', [[1000, 10], [5000, 90], [20000, 10], [QUIET, 7]], [117]),
        commits('an eleventh block pushes the first out of the floor', [[1000, 10], [5000, 100], [20000, 10], [QUIET, 7]], []),
        commits('speech frames need not be in a row', [[QUIET, 10], [SPEECH, 5], [QUIET, 3], [SPEECH, 5], [QUIET, 7]], [30]),
        commits('one speech frame starts a quiet run again', [[QUIET, 10], [SPEECH, 10], [QUIET, 6], SPEECH, [QUIET, 7]], [34]),
        commits('a pause before enough speech is not kept for later', [[QUIET, 10], [SPEECH, 9], [QUIET, 7], SPEECH, [QUIET, 7]], [34]),
        commits('a long silence sends one commit', [[QUIET, 10], [SPEECH, 10], [QUIET, 40]], [27]),
        commits('after a commit nine speech frames send nothing', [[QUIET, 10], [SPEECH, 10], [QUIET, 7], [SPEECH, 9], [QUIET, 7]], [27]),
        commits('after a commit ten speech frames and a pause send the next', [[QUIET, 10], [SPEECH, 10], [QUIET, 7], [SPEECH, 10], [QUIET, 7]], [27, 44]),
        commits('the floor does not start again at a commit', [[2000, 10], [20000, 10], [QUIET, 7], [15000, 10], [QUIET, 7]], [27]),
    ]


def vectors(cases):
    return '[\n' + ',\n'.join('  ' + json.dumps(case, ensure_ascii=False) for case in cases) + '\n]\n'


def save_scenes():
    stamp = '1000:0:r_aaaaaaaaaaaa'
    first_run = ('placeholder', 'privacyLine', 'firstPage')

    def page(body='', source='typed', mood=None):
        return {'body': body, 'mood': mood, 'energy': None, 'source': source}

    def drawn(document):
        return {'t': 'page', 'id': DAY, 'seq': 10, 'f': {field: [document[field], stamp] for field in ('mood', 'energy', 'source')},
                'x': {'body': {'text': document['body'], 'rev': 1, 'merged': False}}}

    def state(*fields):
        return {'t': 'journalState', 'id': 'journalState', 'seq': 11, 'f': {field: ['retired', stamp] for field in fields}}

    # `over` is the page the words were spoken over, and None where the save writes the mark alone.
    def scene(name, body, source, mark, over, records, now, decision, while_page=None, saves=None):
        given = {'action': 'SaveSpoken', 'input': {'day': DAY, 'body': body, 'source': source, 'mark': mark, 'whilePage': while_page, 'typedOver': over},
                 'records': {'drawn': records}, 'ids': [], 'now': now, 'offsetSeconds': 0}
        if saves is not None: given.update(anonymous=True, saves=saves)
        return {'name': name, 'input': given, 'expect': {'decision': decision}}

    def write(mark, *changes, supersede=None):
        gesture = {'changes': list(changes), 'atomic': len(changes) > 1, 'hold': False, 'guards': [], 'retire': [], 'cmd': None, 'predict': [],
                   'local': [{'key': 'talkTake', 'value': mark}]}
        if supersede is not None: gesture['supersede'] = supersede
        return {'write': {'gesture': gesture, 'result': None}}

    def wrote(text, over, **fields):
        return {'op': 'write', 't': 'page', 'id': DAY, **({'f': fields} if fields else {}), 'x': {'body': {'text': text, 'from': over}}}

    def answered(**fields):
        return {'op': 'write', 't': 'page', 'id': DAY, 'f': fields}

    def retires(*fields):
        return {'op': 'write', 't': 'journalState', 'id': 'journalState', 'f': {field: 'retired' for field in fields}}

    before, first, both = 'Up early.\n', 'Walked to the river.', 'Walked to the river. Cold water.'
    one, whole = placed(before, [first]), placed(before, [both])
    found, spoken, ended, rated = page(before, mood=7), page(one, 'spoken', 7), page(whole, 'spoken', 7), page(first, 'spoken', 7)
    pressed = mark_of(before, [], [NOON])
    settled = mark_of(before, [first], [NOON + 3900])
    bridged = mark_of(before, [first], [NOON + 4450, NOON + 4500])
    alone = mark_of('', [first], [NOON + 3900])
    local, claimed = page('Local', mood=3), placed('Local', [first])
    joined = page(placed('Account words.', [first]), 'spoken', 7)
    large = 'a' * 131051 + '\n\n' + first
    return [
        scene('the press writes the mark alone', None, 'spoken', pressed, None, [drawn(found)], NOON, write(pressed)),
        scene('the first settled turn saves the page as spoken with its mark', one, 'spoken', settled, found, [drawn(found)], NOON + 3900,
              write(settled, wrote(one, before, source='spoken'), retires(*first_run))),
        scene('spoken words on a day with no page create it', first, 'spoken', alone, page(), [], NOON + 3900,
              write(alone, wrote(first, '', source='spoken'), retires(*first_run))),
        scene('a bridge adds its session to the mark alone', None, 'spoken', bridged, None, [drawn(spoken)], NOON + 4500, write(bridged)),
        scene('the last save writes the page and clears the mark', whole, 'spoken', None, spoken, [drawn(spoken)], NOON + 6800,
              write(None, wrote(whole, one), retires(*first_run))),
        scene('a save of the page as it was last saved clears the mark alone', one, 'spoken', None, spoken, [drawn(spoken)], NOON + 6800, write(None)),
        scene('words that a typed page holds already leave it typed', one, 'spoken', settled, page(one, mood=7), [drawn(page(one, mood=7))], NOON + 3900, write(settled)),
        scene('the mark is cleared alone', None, 'spoken', None, None, [drawn(spoken)], NOON + 6800, write(None)),
        scene('words saved after midnight stand on the day they were spoken', one, 'spoken', settled, found, [drawn(found)], NOON + 86400000,
              write(settled, wrote(one, before, source='spoken'), retires(*first_run))),
        scene('a page over 131,072 bytes is refused and nothing is written', large, 'spoken', mark_of('a' * 131051, [first], [NOON + 3900]), page('a' * 131051),
              [drawn(page('a' * 131051))], NOON + 3900,
              {'refuse': {'invalid': {'rule': 'page.body', 'path': 'body', 'reason': 'tooLong', 'max': 131072, 'unit': 'bytes', 'measured': 131073}}}),
        scene('signed out, a take writes the day whole in the place of its earlier save, with the mark', claimed, 'spoken', mark_of('Local', [first], [NOON + 3900]), local,
              [drawn(local), state(*first_run, 'scales')], NOON + 3900,
              write(mark_of('Local', [first], [NOON + 3900]), wrote(claimed, '', mood=3, source='spoken'), retires(*first_run, 'scales'), supersede=['g1']),
              saves=[{'gestureId': 'g1', 'day': DAY}]),
        scene('a guarded save writes while the page has the digest', whole, 'spoken', None, spoken, [drawn(spoken)], NOON + 60000,
              write(None, wrote(whole, one), retires(*first_run)), while_page=digest(one)),
        scene('a guarded save changes nothing once the page has changed', whole, 'spoken', None, spoken, [drawn(page(one + ' And home.', 'spoken', 7))], NOON + 60000,
              {'unchanged': {'result': None}}, while_page=digest(one)),
        scene('the mark is cleared on a page that has changed', None, 'spoken', None, None, [drawn(page(one + ' And home.', 'spoken', 7))], NOON + 60000, write(None)),
        scene('Undo saves the page and its source as they were and clears the mark', before, 'typed', None, ended, [drawn(ended)], NOON + 9000,
              write(None, wrote(before, whole, source='typed'), retires(*first_run)), while_page=digest(whole)),
        scene('Undo on a day that had no page removes it', '', 'typed', None, page(first, 'spoken'), [drawn(page(first, 'spoken'))], NOON + 9000,
              write(None, wrote('', first, source='typed')), while_page=digest(first)),
        scene('Undo on a day that held an answer and no words leaves the answer', '', 'typed', None, rated, [drawn(rated)], NOON + 9000,
              write(None, wrote('', first, source='typed')), while_page=digest(first)),
        scene('signed out, Undo takes the day\'s save back and leaves the answer', '', 'typed', None, rated, [drawn(rated), state(*first_run, 'scales')], NOON + 9000,
              write(None, answered(mood=7), retires(*first_run, 'scales'), supersede=['g1']), while_page=digest(first), saves=[{'gestureId': 'g1', 'day': DAY}]),
        scene('signed out, words spoken over a page join the one the device draws', first, 'spoken', alone, page(), [drawn(local), state(*first_run, 'scales')], NOON + 3900,
              write(alone, wrote(claimed, '', mood=3, source='spoken'), retires(*first_run, 'scales'), supersede=['g1']), saves=[{'gestureId': 'g1', 'day': DAY}]),
        scene('words spoken over a page are sent with it, whatever has come since', first, 'spoken', alone, page(), [drawn(page('Account words.', mood=7))], NOON + 3900,
              write(alone, wrote(first, '', source='spoken'), retires(*first_run))),
        scene('the next settled turn is spoken over the words the take saved', both, 'spoken', None, page(first, 'spoken'), [drawn(joined)], NOON + 6800,
              write(None, wrote(both, first), retires(*first_run))),
        scene('a passage emptied after it joined a page takes out its own words alone', '', 'typed', None, page(first, 'spoken'), [drawn(joined)], NOON + 6800,
              write(None, wrote('', first, source='typed'))),
    ]


TAKE_MAX, OPEN_WAIT, END_WAIT, BRIDGE_WAIT, BRIDGE_RETRY, RESULT_POLL, RECOVER_FOR = 600000, 15000, 15000, 10000, 2000, 5000, 600000
DAY_MARGIN = 5000
COMMIT, END = {'type': 'commit'}, {'type': 'end'}
MIC_OPEN, MIC_CLOSED = {'microphone': 'open'}, {'microphone': 'closed'}
KEEP = object()
FIRST = 'Walked to the river.'


class U(str):
    """Words shown and not saved."""


def audio(first, last):
    return {'audio': [first, last]}


def door(call):
    return {'open': call}


def shut(call):
    return {'close': call}


def read(call):
    return {'read': call}


def started(call):
    return dict(WIRE['liveEvents'][0], callId=call)


def text(turn, delta):
    return {'type': 'text', 'turn': turn, 'delta': delta}


def turn(number, words):
    return {'type': 'turn', 'turn': number, 'text': words}


# A session's last message: the fixture's, with these words.
def last(key, words):
    return dict(copy.deepcopy(WIRE['liveTerminals'][key]), text=words)


# A first message that refuses: the fixture's.
def refusal(code):
    return copy.deepcopy(WIRE['liveFirstFailures'][code])


def heard(call, message):
    return {'heard': {'callId': call, 'message': message}}


def lost(call):
    return {'lost': {'callId': call}}


def result(call, **answer):
    return {'result': {'callId': call, **answer}}


# One story. Every argument of `step` states what that step's outputs are; what a step does not name stands as the
# step before left it. The methods measure and join: `shown` and `saved` are each session's part, `heard` each
# session's last message, and a step that names `saved`, `heard` or `marked` is a write of the mark.
class Story:
    def __init__(self, name, body=None, source='typed', offset=0, calls=(A,)):
        self.name, self.before, self.calls = name, text_of(body), list(calls)
        self.given = {'offsetSeconds': offset, 'page': None if body is None else {'body': body, 'source': source}, 'mark': None, 'callIds': list(calls)}
        self.steps, self.end, self.recovered = [], None, None
        self.phase, self.shown, self.parts, self.heard, self.marked, self.mark, self.wake = None, [], [], [], False, None, None
        self.stored, self.source = body, source

    # A mark found with no take in memory, and the page it was written with or the page another hand left.
    @classmethod
    def found(cls, name, before, parts, heard, calls=(A,), source='spoken', stored=None):
        story = cls(name)
        story.before, story.parts, story.heard, story.marked, story.calls = before, parts, heard, True, list(calls)
        story.mark = mark_of(before, parts, heard, calls)
        story.stored, story.source = placed(before, parts) if stored is None else stored, source
        story.given.update(page={'body': story.stored, 'source': source}, mark=copy.deepcopy(story.mark), callIds=[])
        return story

    def step(self, at, given, phase=None, do=(), send=(), shown=None, saved=None, source=None, heard=None, marked=None, stored=KEEP, wake=KEEP):
        if phase is not None: self.phase = phase
        if shown is not None: self.shown = shown
        if source is not None: self.source = source
        if saved is not None: self.parts, self.stored = saved, placed(self.before, saved) or None
        if stored is not KEEP: self.stored = stored
        if heard is not None: self.heard = heard
        if marked is not None: self.marked = marked
        if saved is not None or heard is not None or marked is not None:
            self.mark = mark_of(self.before, self.parts, self.heard, self.calls, text_of(self.stored)) if self.marked else None
        if wake is not KEEP: self.wake = wake
        self.steps.append({'at': at, 'in': given, 'out': {
            'phase': self.phase, 'do': list(do), 'send': list(send), 'page': self.steps[-1]['out']['page'] if given and 'changed' in given else self.page(),
            'saved': None if self.stored is None else {'body': self.stored, 'source': self.source},
            'mark': copy.deepcopy(self.mark), 'wakeAt': self.wake}})

    # The store's word that a save of the step before did not commit: the page and the mark it holds, which the step's
    # outputs state, are the input's.
    def unsaved(self, at, **outputs):
        self.step(at, None, **outputs)
        out = self.steps[-1]['out']
        self.steps[-1]['in'] = {'unsaved': {'page': copy.deepcopy(out['saved']), 'mark': copy.deepcopy(out['mark'])}}

    # What is shown: the stored page once a recovery reads it, and before that the page with every word of the take.
    def page(self):
        if self.phase in ('recovering', 'recovered'): return {'text': text_of(self.stored), 'unsettled': []}
        runs = [run for part in self.shown for run in part if run]
        if not runs: return {'text': self.before, 'unsettled': []}
        head = head_of(self.before)
        words, ranges = head + '\n\n' if head else '', []
        for index, run in enumerate(runs):
            if index: words += ' '
            if isinstance(run, U): ranges.append([utf16(words), utf16(words) + utf16(run)])
            words += run
        return {'text': words, 'unsettled': ranges}

    # A take begins on the page as stored: the words there become the page's text before it.
    def begins(self, calls):
        self.before, self.calls, self.shown, self.parts, self.heard = text_of(self.stored), list(calls), [], [], []

    def ends(self, cause, code=None, heard=True, turns=0, commits=0, bridges=0):
        self.end = {'cause': cause, 'code': code, 'heard': heard, 'turns': turns, 'commits': commits, 'bridges': bridges}

    def recovers(self, cause='recovered', answered=0):
        self.recovered = {'cause': cause, 'answered': answered}

    def document(self):
        return {'format': 'journal-take/v1', 'name': self.name, 'given': self.given, 'steps': self.steps, 'end': self.end, 'recovered': self.recovered}


def pressed(name, body='Up early.\n', calls=(A,), at=NOON, **given):
    story = Story(name, body, calls=calls, **given)
    story.step(at, {'press': True}, phase='connecting', do=[door(A)], heard=[at], marked=True, wake=at + OPEN_WAIT)
    return story


def opening(name, body='Up early.\n', calls=(A,), at=NOON, **given):
    story = pressed(name, body, calls, at, **given)
    story.step(at + 400, heard(A, started(A)), phase='listening', do=[MIC_OPEN], wake=at + TAKE_MAX)
    return story


# A quick open (D-7): the microphone opens at the press, ahead of §4's check, and keeps what it captures, BRIDGE_WAIT of
# it at most: the service reads no more than LIVE_BURST ahead of `started`, so a quick open with no `started` within
# BRIDGE_WAIT of the press is dropped as OPEN_WAIT drops a slow one.
QUICK_WAIT = BRIDGE_WAIT


def listening(name, body='Up early.\n', calls=(A,), at=NOON, wake=None, **given):
    story = Story(name, body, calls=calls, **given)
    story.step(at, {'listen': True}, phase='connecting', do=[MIC_OPEN], wake=wake or at + QUICK_WAIT)
    return story


# §4's check of a quick open passed: the door opens and the mark is written, and its wait still counts from the press.
def checked(story, at, call=A, wake=KEEP):
    story.step(at, {'checked': True}, do=[door(call)], heard=[at], marked=True, wake=wake)


# A quiet second, twelve frames of speech and a pause, then the turn's words and its final text.
def first_turn(story, at=NOON + 500):
    story.step(at, {'frames': [[QUIET, 10], [SPEECH, 12], [QUIET, 7]]}, send=[audio(1, 29), COMMIT])
    story.step(at + 2900, heard(A, text(1, 'Walked to the river')), shown=[[U('Walked to the river')]])
    story.step(at + 3400, heard(A, turn(1, FIRST)), shown=[[FIRST]], saved=[FIRST], source='spoken', heard=[at + 3400])


# Speech under way and a second turn's first word.
def second_words(story, at=NOON + 4000):
    story.step(at, {'frames': [[SPEECH, 5]]}, send=[audio(30, 34)])
    story.step(at + 450, heard(A, text(2, 'Cold')), shown=[[FIRST, U('Cold')]])


def two_commits(story, at=NOON + 500):
    story.step(at, {'frames': [[QUIET, 10], [SPEECH, 12], [QUIET, 7], [SPEECH, 11], [QUIET, 7]]}, send=[audio(1, 29), COMMIT, audio(30, 47), COMMIT])


def open_stories():
    T, out = NOON, []
    s = opening('open-and-end')
    s.step(T + 500, {'frames': [[QUIET, 10], [SPEECH, 12], [QUIET, 7]]}, send=[audio(1, 29), COMMIT])
    s.step(T + 3400, heard(A, text(1, 'Walked to')), shown=[[U('Walked to')]])
    s.step(T + 3500, heard(A, text(1, ' the river')), shown=[[U('Walked to the river')]])
    s.step(T + 3900, heard(A, turn(1, FIRST)), shown=[[FIRST]], saved=[FIRST], source='spoken', heard=[T + 3900])
    s.step(T + 4000, {'frames': [[SPEECH, 11], [QUIET, 7]]}, send=[audio(30, 47), COMMIT])
    s.step(T + 5800, heard(A, text(2, 'Cold')), shown=[[FIRST, U('Cold')]])
    s.step(T + 6000, {'end': True}, phase='ending', do=[MIC_CLOSED], send=[END], wake=T + 6000 + END_WAIT)
    s.step(T + 6800, heard(A, last('completed', FIRST + ' Cold water.')), phase='ended', shown=[[FIRST + ' Cold water.']], saved=[FIRST + ' Cold water.'], marked=False, wake=None)
    s.ends('person', turns=2, commits=2); out.append(s)

    s = pressed('open-refused')
    s.step(T + 300, heard(A, refusal('funding_required')), phase='ended', marked=False, wake=None)
    s.ends('refused', 'funding_required', heard=False); out.append(s)

    s = pressed('open-provider-unavailable')
    s.step(T + 10300, heard(A, last('provider_unavailable', '')), phase='ended', marked=False, wake=None)
    s.ends('refused', 'provider_unavailable', heard=False); out.append(s)

    s = pressed('open-unopened')
    s.step(T + 300, {'unopened': {'callId': A, 'code': 'offline'}}, phase='ended', marked=False, wake=None)
    s.ends('refused', 'offline', heard=False); out.append(s)

    s = pressed('open-lost')
    s.step(T + 2300, lost(A), phase='ended', marked=False, wake=None)
    s.ends('refused', heard=False); out.append(s)

    s = Story('open-near-day-end', 'Up early.\n', calls=())
    s.step(T + 43200000 - END_WAIT, {'press': True}, phase='ended')
    s.ends('dayEnd', heard=False); out.append(s)

    s = pressed('end-while-connecting')
    s.step(T + 200, {'end': True}, phase='ended', do=[shut(A)], marked=False, wake=None)
    s.ends('person', heard=False); out.append(s)

    s = pressed('open-no-started')
    s.step(T + OPEN_WAIT, {'clock': True}, phase='ended', do=[shut(A)], marked=False, wake=None)
    s.ends('refused', heard=False); out.append(s)

    s = Story('open-near-day-end-full-page', 'a' * 131070, calls=())
    s.step(T + 43200000 - END_WAIT, {'press': True}, phase='ended')
    s.ends('dayEnd', heard=False); out.append(s)

    # A press twenty seconds before midnight is END_WAIT before the take's day's end, DAY_MARGIN before midnight, to the millisecond.
    s = Story('open-within-end-wait-of-the-takes-days-end', 'Up early.\n', calls=())
    s.step(T + 43200000 - DAY_MARGIN - END_WAIT, {'press': True}, phase='ended')
    s.ends('dayEnd', heard=False); out.append(s)

    s = Story.found('press-with-mark-standing', 'Up early.\n', [FIRST], [T + 5800])
    s.given['callIds'] = [B]
    s.begins((B,))
    s.step(T + 60000, {'press': True}, phase='connecting', do=[door(B)], heard=[T + 60000], wake=T + 60000 + OPEN_WAIT)
    s.step(T + 60400, heard(B, started(B)), phase='listening', do=[MIC_OPEN], wake=T + 60000 + TAKE_MAX)
    s.step(T + 60500, {'frames': [[QUIET, 10], [SPEECH, 12], [QUIET, 7]]}, send=[audio(1, 29), COMMIT])
    s.step(T + 63900, heard(B, turn(1, 'Tea first.')), shown=[['Tea first.']], saved=['Tea first.'], heard=[T + 63900])
    out.append(s)
    return out


def quick_stories():
    T, R, out = NOON, NOON + 60000, []
    before, water, expiry = 'Up early.\n', FIRST + ' Cold water.', NOON + 5800 + RECOVER_FOR
    s = listening('quick-open-and-end')
    s.step(T + 100, {'frames': [[QUIET, 10], [SPEECH, 3]]})
    checked(s, T + 1400)
    s.step(T + 1500, {'frames': [[SPEECH, 2]]})
    s.step(T + 2000, heard(A, started(A)), phase='listening', send=[audio(1, 15)], wake=T + TAKE_MAX)
    s.step(T + 2100, {'frames': [[SPEECH, 7], [QUIET, 7]]}, send=[audio(16, 29), COMMIT])
    s.step(T + 5000, heard(A, turn(1, FIRST)), shown=[[FIRST]], saved=[FIRST], source='spoken', heard=[T + 5000])
    s.step(T + 5200, {'end': True}, phase='ending', do=[MIC_CLOSED], send=[END], wake=T + 5200 + END_WAIT)
    s.step(T + 5900, heard(A, last('completed', FIRST)), phase='ended', marked=False, wake=None)
    s.ends('person', turns=1, commits=1); out.append(s)

    # Another hand writes the page while the check runs: the take's words follow the page as the check finds it.
    laptop = 'Up early.\n\nFrom the laptop.'
    s = listening('quick-page-changed-before-the-check')
    s.step(T + 100, {'frames': [[QUIET, 10], [SPEECH, 3]]})
    s.step(T + 1350, {'changed': {'body': laptop, 'source': 'typed'}}, stored=laptop)
    s.begins((A,))
    checked(s, T + 1400)
    s.step(T + 2000, heard(A, started(A)), phase='listening', send=[audio(1, 13)], wake=T + TAKE_MAX)
    s.step(T + 5000, heard(A, turn(1, FIRST)), shown=[[FIRST]], saved=[FIRST], source='spoken', heard=[T + 5000])
    out.append(s)

    s = listening('quick-refused-by-the-check', calls=())
    s.step(T + 100, {'frames': [[QUIET, 10], [SPEECH, 12]]})
    s.step(T + 2300, {'checked': False}, phase='ended', do=[MIC_CLOSED], wake=None)
    s.ends('refused', heard=False); out.append(s)

    s = listening('quick-first-failed')
    s.step(T + 100, {'frames': [[QUIET, 10], [SPEECH, 3]]})
    checked(s, T + 1400)
    s.step(T + 1700, heard(A, refusal('funding_required')), phase='ended', do=[MIC_CLOSED], marked=False, wake=None)
    s.ends('refused', 'funding_required', heard=False); out.append(s)

    s = listening('quick-lost-before-started')
    s.step(T + 100, {'frames': [[QUIET, 10], [SPEECH, 3]]})
    checked(s, T + 1400)
    s.step(T + 3000, lost(A), phase='ended', do=[MIC_CLOSED], marked=False, wake=None)
    s.ends('refused', heard=False); out.append(s)

    # What a quick open keeps is bounded by BRIDGE_WAIT from the press: the wait's end drops it with the door.
    s = listening('quick-no-started')
    s.step(T + 100, {'frames': [[QUIET, 10], [SPEECH, 3]]})
    checked(s, T + 1400)
    s.step(T + 1500, {'frames': [[SPEECH, 85]]})
    s.step(T + QUICK_WAIT, {'clock': True}, phase='ended', do=[MIC_CLOSED, shut(A)], marked=False, wake=None)
    s.ends('refused', heard=False); out.append(s)

    # A hold lifted with speech kept, whose session never said `started`: the speech is dropped unsent, and the take ends
    # as the drop's refusal ends one, not as the person's end, so the band says why their words are not on the page.
    def lifted(name):
        story = listening(name)
        story.step(T + 100, {'frames': [[QUIET, 10], [SPEECH, 12], [QUIET, 7]]})
        checked(story, T + 3000)
        story.step(T + 3100, {'end': True}, phase='ending', do=[MIC_CLOSED])
        return story

    s = lifted('quick-lift-then-failed')
    s.step(T + 3600, heard(A, refusal('funding_required')), phase='ended', marked=False, wake=None)
    s.ends('refused', 'funding_required', heard=False); out.append(s)

    s = lifted('quick-lift-then-unopened')
    s.step(T + 3600, {'unopened': {'callId': A, 'code': 'busy'}}, phase='ended', marked=False, wake=None)
    s.ends('refused', 'busy', heard=False); out.append(s)

    s = lifted('quick-lift-then-lost')
    s.step(T + 3600, lost(A), phase='ended', marked=False, wake=None)
    s.ends('refused', heard=False); out.append(s)

    s = lifted('quick-lift-then-no-started')
    s.step(T + QUICK_WAIT, {'clock': True}, phase='ended', do=[shut(A)], marked=False, wake=None)
    s.ends('refused', heard=False); out.append(s)

    # A hold lifted before §4's check answers (D-6): the speech it kept is sent at `started`, then `end`.
    s = listening('quick-hold-lifted-before-the-check')
    s.step(T + 100, {'frames': [[QUIET, 10], [SPEECH, 12], [QUIET, 7]]})
    s.step(T + 3000, {'end': True}, phase='ending', do=[MIC_CLOSED])
    checked(s, T + 3200)
    s.step(T + 3600, heard(A, started(A)), send=[audio(1, 29), COMMIT, END], wake=T + 3600 + END_WAIT)
    s.step(T + 5000, heard(A, turn(1, FIRST)), shown=[[FIRST]], saved=[FIRST], source='spoken', heard=[T + 5000])
    s.step(T + 5400, heard(A, last('completed', FIRST)), phase='ended', marked=False, wake=None)
    s.ends('person', turns=1, commits=1); out.append(s)

    s = listening('quick-hold-lifted-before-started')
    s.step(T + 100, {'frames': [[QUIET, 10], [SPEECH, 12], [QUIET, 7]]})
    checked(s, T + 3000)
    s.step(T + 3100, {'end': True}, phase='ending', do=[MIC_CLOSED])
    s.step(T + 3600, heard(A, started(A)), send=[audio(1, 29), COMMIT, END], wake=T + 3600 + END_WAIT)
    s.step(T + 4400, heard(A, last('completed', FIRST)), phase='ended', shown=[[FIRST]], saved=[FIRST], source='spoken', marked=False, wake=None)
    s.ends('person', commits=1); out.append(s)

    # Kept audio with no speech frame opens no session; a check that answers after the end opens none either.
    s = listening('quick-ended-before-the-check-without-speech', calls=())
    s.step(T + 100, {'frames': [[QUIET, 8]]})
    s.step(T + 900, {'end': True}, phase='ended', do=[MIC_CLOSED], wake=None)
    s.step(T + 1200, {'checked': True})
    s.ends('person', heard=False); out.append(s)

    s = listening('quick-ended-before-started-without-speech')
    s.step(T + 100, {'frames': [[QUIET, 12]]})
    checked(s, T + 1400)
    s.step(T + 1500, {'end': True}, phase='ended', do=[MIC_CLOSED, shut(A)], marked=False, wake=None)
    s.ends('person', heard=False); out.append(s)

    s = listening('quick-background-drops-what-it-kept')
    s.step(T + 100, {'frames': [[QUIET, 10], [SPEECH, 12]]})
    checked(s, T + 2300)
    s.step(T + 2400, {'background': True}, phase='ended', do=[MIC_CLOSED, shut(A)], marked=False, wake=None)
    s.ends('background', heard=False); out.append(s)

    # A microphone that will not open at the press ends the take before §4's check is read.
    s = listening('quick-microphone-not-opened', calls=())
    s.step(T + 50, {'captureFailed': True}, phase='ended', do=[MIC_CLOSED], wake=None)
    s.step(T + 600, {'checked': True})
    s.ends('capture', heard=False); out.append(s)

    s = Story('quick-near-day-end', 'Up early.\n', calls=())
    s.step(T + 43200000 - END_WAIT, {'listen': True}, phase='ended')
    s.ends('dayEnd', heard=False); out.append(s)

    s = Story('quick-page-full', 'a' * 131070, calls=())
    s.step(T, {'listen': True}, phase='ended')
    s.ends('pageFull', heard=False); out.append(s)

    # The take's day's end comes while the check runs: the speech it kept waits for `started`, and then the check
    # answers within END_WAIT of the day's end, which refuses the take there.
    late = T + 43200000 - DAY_MARGIN - END_WAIT - 1000
    s = listening('quick-day-end-before-the-check', calls=(), at=late, wake=late + 1000)
    s.step(late + 100, {'frames': [[SPEECH, 5]]})
    s.step(late + 1000, {'clock': True}, phase='ending', do=[MIC_CLOSED], wake=late + QUICK_WAIT)
    s.step(late + 1500, {'checked': True}, phase='ended', wake=None)
    s.ends('dayEnd', heard=False); out.append(s)

    # A hold lifted with speech kept, and the check answers within END_WAIT of the day's end: the day's end ends it.
    s = listening('quick-lift-then-the-day-ends-at-the-check', calls=(), at=late, wake=late + 1000)
    s.step(late + 100, {'frames': [[SPEECH, 5]]})
    s.step(late + 600, {'end': True}, phase='ending', do=[MIC_CLOSED], wake=late + QUICK_WAIT)
    s.step(late + 1500, {'checked': True}, phase='ended', wake=None)
    s.ends('dayEnd', heard=False); out.append(s)

    # A recovery reads on while a quick open waits for its check, and the check's door ends it as a press does.
    s = Story.found('quick-open-over-a-recovery', before, [FIRST], [T + 5800])
    s.given['callIds'] = [B]
    s.step(R, {'recover': True}, phase='recovering', do=[read(A)], wake=expiry)
    s.begins((B,))
    s.step(R + 1000, {'listen': True}, phase='connecting', do=[MIC_OPEN], wake=R + 1000 + QUICK_WAIT)
    s.step(R + 1100, {'frames': [[QUIET, 10], [SPEECH, 5]]})
    s.step(R + 2600, result(A, code='conflict'), wake=R + 2600 + RESULT_POLL)
    checked(s, R + 2800, B, wake=R + 1000 + QUICK_WAIT)
    s.recovers('press')
    s.step(R + 3200, heard(B, started(B)), phase='listening', send=[audio(1, 15)], wake=R + 1000 + TAKE_MAX)
    s.step(R + 5200, result(A, message=last('went_away', water)))
    out.append(s)

    s = Story.found('quick-refused-over-a-recovery', before, [FIRST], [T + 5800])
    s.step(R, {'recover': True}, phase='recovering', do=[read(A)], wake=expiry)
    s.begins(())
    s.step(R + 1000, {'listen': True}, phase='connecting', do=[MIC_OPEN], wake=R + 1000 + QUICK_WAIT)
    s.step(R + 1100, {'frames': [[QUIET, 10], [SPEECH, 5]]})
    s.step(R + 2600, {'checked': False}, phase='recovering', do=[MIC_CLOSED], wake=expiry)
    s.ends('refused', heard=False)
    s.step(R + 2800, result(A, message=last('went_away', water)), phase='recovered', stored=placed(before, [water]), marked=False, wake=None)
    s.recovers(answered=1); out.append(s)

    s = ended_take('quick-open-withdraws-undo-once-checked')
    s.given['callIds'] = [A, B]
    s.begins((B,))
    s.step(T + 6000, {'listen': True}, phase='connecting', do=[MIC_OPEN], wake=T + 6000 + QUICK_WAIT)
    checked(s, T + 6400, B)
    s.step(T + 6500, {'end': True}, phase='ended', do=[MIC_CLOSED, shut(B)], marked=False, wake=None)
    s.step(T + 7000, {'undo': True})
    s.ends('person', heard=False); out.append(s)

    s = ended_take('undo-after-a-quick-open-that-opened-nothing')
    s.step(T + 6000, {'listen': True}, phase='connecting', do=[MIC_OPEN], wake=T + 6000 + QUICK_WAIT)
    s.step(T + 6100, {'frames': [[QUIET, 6]]})
    s.step(T + 6700, {'end': True}, phase='ended', do=[MIC_CLOSED], wake=None)
    s.step(T + 7000, {'undo': True}, shown=[[]], saved=[], source='typed')
    s.ends('person', heard=False); out.append(s)
    return out


def word_stories():
    T, out = NOON, []
    s = opening('open-empty-page', None)
    s.step(T + 500, {'frames': [[QUIET, 10], [SPEECH, 12], [QUIET, 7]]}, send=[audio(1, 29), COMMIT])
    s.step(T + 3900, heard(A, turn(1, 'Slept well.')), shown=[['Slept well.']], saved=['Slept well.'], source='spoken', heard=[T + 3900])
    out.append(s)

    s = opening('page-trailing-whitespace', 'Up early.\u0085 \u00a0\n')
    s.step(T + 500, {'frames': [[QUIET, 10], [SPEECH, 12], [QUIET, 7]]}, send=[audio(1, 29), COMMIT])
    s.step(T + 3900, heard(A, turn(1, FIRST)), shown=[[FIRST]], saved=[FIRST], source='spoken', heard=[T + 3900])
    out.append(s)

    s = opening('turn-out-of-order'); two_commits(s)
    s.step(T + 5300, heard(A, text(1, 'Rain all')), shown=[[U('Rain all')]])
    s.step(T + 5400, heard(A, text(2, 'Tea first')), shown=[[U('Rain all'), U('Tea first')]])
    s.step(T + 5600, heard(A, turn(2, 'Tea first.')), shown=[[U('Rain all'), 'Tea first.']], saved=['Tea first.'], source='spoken', heard=[T + 5600])
    s.step(T + 5900, heard(A, turn(1, 'Rain all morning.')), shown=[['Rain all morning.', 'Tea first.']], saved=['Rain all morning. Tea first.'], heard=[T + 5900])
    out.append(s)

    s = opening('turn-empty')
    s.step(T + 500, {'frames': [[QUIET, 10], [SPEECH, 12], [QUIET, 7]]}, send=[audio(1, 29), COMMIT])
    s.step(T + 3900, heard(A, turn(1, '')), heard=[T + 3900])
    s.step(T + 4000, {'frames': [[SPEECH, 11], [QUIET, 7]]}, send=[audio(30, 47), COMMIT])
    s.step(T + 5800, heard(A, text(2, 'Tea first')), shown=[[U('Tea first')]])
    s.step(T + 6100, heard(A, turn(2, 'Tea first.')), shown=[['Tea first.']], saved=['Tea first.'], source='spoken', heard=[T + 6100])
    s.step(T + 6500, {'end': True}, phase='ending', do=[MIC_CLOSED], send=[END], wake=T + 6500 + END_WAIT)
    s.step(T + 7100, heard(A, last('completed', 'Tea first.')), phase='ended', marked=False, wake=None)
    s.ends('person', turns=1, commits=2); out.append(s)

    long = 'Kept talking without a pause.'
    s = opening('turn-forced')
    s.step(T + 500, {'frames': [[QUIET, 10], [SPEECH, 30]]}, send=[audio(1, 40)])
    s.step(T + 4600, heard(A, text(1, 'Kept talking')), shown=[[U('Kept talking')]])
    s.step(T + 60500, heard(A, turn(1, long)), shown=[[long]], saved=[long], source='spoken', heard=[T + 60500])
    s.step(T + 60600, heard(A, text(2, 'And on')), shown=[[long, U('And on')]])
    s.step(T + 61000, {'end': True}, phase='ending', do=[MIC_CLOSED], send=[END], wake=T + 61000 + END_WAIT)
    s.step(T + 61700, heard(A, last('completed', long + ' And on.')), phase='ended', shown=[[long + ' And on.']], saved=[long + ' And on.'], marked=False, wake=None)
    s.ends('person', turns=2); out.append(s)

    s = opening('delta-after-settled'); first_turn(s)
    s.step(T + 4000, heard(A, text(1, ' again')))
    out.append(s)

    s = opening('turn-unseen'); two_commits(s)
    s.step(T + 5300, heard(A, turn(2, 'Tea first.')), shown=[['Tea first.']], saved=['Tea first.'], source='spoken', heard=[T + 5300])
    s.step(T + 5400, heard(A, text(4, 'Later')), shown=[['Tea first.', U('Later')]])
    s.step(T + 5600, heard(A, turn(1, 'Rain all morning.')), shown=[['Rain all morning.', 'Tea first.', U('Later')]], saved=['Rain all morning. Tea first.'], heard=[T + 5600])
    out.append(s)

    whole = 'Walked down to the river. Cold water today.'
    s = opening('ended-text-replaces-part'); first_turn(s)
    s.step(T + 4000, {'frames': [[SPEECH, 11], [QUIET, 7]]}, send=[audio(30, 47), COMMIT])
    s.step(T + 5800, heard(A, text(2, 'Cold')), shown=[[FIRST, U('Cold')]])
    s.step(T + 6000, {'end': True}, phase='ending', do=[MIC_CLOSED], send=[END], wake=T + 6000 + END_WAIT)
    s.step(T + 6800, heard(A, last('completed', whole)), phase='ended', shown=[[whole]], saved=[whole], marked=False, wake=None)
    s.ends('person', turns=2, commits=2); out.append(s)

    s = opening('multibyte', 'Déjà vu.\n'); two_commits(s)
    s.step(T + 5300, heard(A, text(1, 'Thé 🍵')), shown=[[U('Thé 🍵')]])
    s.step(T + 5600, heard(A, turn(1, 'Thé 🍵 chaud.')), shown=[['Thé 🍵 chaud.']], saved=['Thé 🍵 chaud.'], source='spoken', heard=[T + 5600])
    s.step(T + 5800, heard(A, text(2, 'Ça va')), shown=[['Thé 🍵 chaud.', U('Ça va')]])
    out.append(s)

    s = opening('page-full', 'a' * 131069)
    s.step(T + 3900, heard(A, turn(1, 'b')), shown=[['b']], saved=['b'], source='spoken', heard=[T + 3900])
    s.step(T + 5600, heard(A, turn(2, 'c')), phase='ending', do=[MIC_CLOSED], send=[END], wake=T + 5600 + END_WAIT)
    s.step(T + 6300, heard(A, last('completed', 'b c')), phase='ended', marked=False, wake=None)
    s.ends('pageFull', turns=2); out.append(s)

    s = Story('open-page-full', 'a' * 131070, calls=())
    s.step(T, {'press': True}, phase='ended')
    s.ends('pageFull', heard=False); out.append(s)

    s = opening('passage-empties'); first_turn(s)
    s.step(T + 4000, {'end': True}, phase='ending', do=[MIC_CLOSED], send=[END], wake=T + 4000 + END_WAIT)
    s.step(T + 4700, heard(A, last('completed', ' ')), phase='ended', shown=[[]], saved=[], source='typed', marked=False, wake=None)
    s.ends('person', turns=1, commits=1); out.append(s)

    s = opening('page-crlf', 'Up\r\nearly.\r\n')
    s.step(T + 500, {'frames': [[QUIET, 10], [SPEECH, 12], [QUIET, 7]]}, send=[audio(1, 29), COMMIT])
    s.step(T + 3900, heard(A, turn(1, FIRST)), shown=[[FIRST]], saved=[FIRST], source='spoken', heard=[T + 3900])
    out.append(s)

    s = opening('page-astral', '🌅 Up early.\n')
    s.step(T + 500, {'frames': [[QUIET, 10], [SPEECH, 12], [QUIET, 7]]}, send=[audio(1, 29), COMMIT])
    s.step(T + 3400, heard(A, text(1, 'Walked to')), shown=[[U('Walked to')]])
    s.step(T + 3900, heard(A, turn(1, FIRST)), shown=[[FIRST]], saved=[FIRST], source='spoken', heard=[T + 3900])
    out.append(s)

    s = opening('turn-combining')
    s.step(T + 500, {'frames': [[QUIET, 10], [SPEECH, 12], [QUIET, 7]]}, send=[audio(1, 29), COMMIT])
    s.step(T + 3400, heard(A, text(1, 'Cafe')), shown=[[U('Cafe')]])
    s.step(T + 3500, heard(A, text(1, '\u0301 noir')), shown=[[U('Cafe\u0301 noir')]])
    s.step(T + 3900, heard(A, turn(1, 'Cafe\u0301 noir.')), shown=[['Cafe\u0301 noir.']], saved=['Cafe\u0301 noir.'], source='spoken', heard=[T + 3900])
    out.append(s)

    s = opening('page-whitespace-alone', ' \n')
    s.step(T + 500, {'frames': [[QUIET, 10], [SPEECH, 12], [QUIET, 7]]}, send=[audio(1, 29), COMMIT])
    s.step(T + 3900, heard(A, turn(1, FIRST)), shown=[[FIRST]], saved=[FIRST], source='spoken', heard=[T + 3900])
    out.append(s)

    s = opening('turn-whitespace-alone'); two_commits(s)
    s.step(T + 5300, heard(A, turn(1, ' ')), heard=[T + 5300])
    s.step(T + 5400, heard(A, text(2, 'Tea first')), shown=[[U('Tea first')]])
    s.step(T + 5600, heard(A, turn(2, 'Tea first.')), shown=[['Tea first.']], saved=['Tea first.'], source='spoken', heard=[T + 5600])
    out.append(s)

    s = opening('page-full-failed', 'a' * 131069)
    s.step(T + 3900, heard(A, turn(1, 'bb')), phase='ending', do=[MIC_CLOSED], send=[END], wake=T + 3900 + END_WAIT)
    s.step(T + 4600, heard(A, last('accounting_unavailable', 'bb')), phase='ended', marked=False, wake=None)
    s.ends('pageFull', 'accounting_unavailable', turns=1); out.append(s)

    laptop = 'Up early.\n\nFrom the laptop.'
    s = opening('other-device-meanwhile'); first_turn(s)
    s.step(T + 4000, {'changed': {'body': laptop, 'source': 'typed'}}, stored=laptop, source='typed')
    s.step(T + 4100, {'frames': [[SPEECH, 11], [QUIET, 7]]}, send=[audio(30, 47), COMMIT])
    s.step(T + 5900, heard(A, turn(2, 'Cold water.')), shown=[[FIRST, 'Cold water.']], saved=[FIRST + ' Cold water.'], source='spoken', heard=[T + 5900])
    out.append(s)
    return out


# A take with a settled turn and a second one unsettled, which the person has ended.
def ending_take(name):
    T = NOON
    s = opening(name); first_turn(s)
    s.step(T + 4000, {'frames': [[SPEECH, 11], [QUIET, 7]]}, send=[audio(30, 47), COMMIT])
    s.step(T + 5800, heard(A, text(2, 'Cold water')), shown=[[FIRST, U('Cold water')]])
    s.step(T + 6000, {'end': True}, phase='ending', do=[MIC_CLOSED], send=[END], wake=T + 6000 + END_WAIT)
    return s


# That take when its `ended` never comes: its last words are saved as they arrived and its mark stays.
def unsettled_end(name):
    T = NOON
    s = ending_take(name)
    s.step(T + 21000, {'clock': True}, phase='ended', do=[shut(A)], shown=[[FIRST + ' Cold water']], saved=[FIRST + ' Cold water'], heard=[T + 5800], wake=None)
    s.ends('person', heard=False, turns=2, commits=2)
    return s


# A take the person ends after one settled turn, whose `ended` comes.
def ended_take(name):
    T = NOON
    s = opening(name); first_turn(s)
    s.step(T + 4000, {'end': True}, phase='ending', do=[MIC_CLOSED], send=[END], wake=T + 4000 + END_WAIT)
    s.step(T + 4700, heard(A, last('completed', FIRST)), phase='ended', marked=False, wake=None)
    s.ends('person', turns=1, commits=1)
    return s


# A take the person ends a minute before the day's end, after one settled turn, whose `ended` comes.
def late_take(name):
    late = NOON + 43200000 - 60000
    s = pressed(name, at=late)
    s.step(late + 400, heard(A, started(A)), phase='listening', do=[MIC_OPEN], wake=NOON + 43200000 - DAY_MARGIN - END_WAIT)
    s.step(late + 3900, heard(A, turn(1, FIRST)), shown=[[FIRST]], saved=[FIRST], source='spoken', heard=[late + 3900])
    s.step(late + 4000, {'end': True}, phase='ending', do=[MIC_CLOSED], send=[END], wake=late + 4000 + END_WAIT)
    s.step(late + 4700, heard(A, last('completed', FIRST)), phase='ended', marked=False, wake=None)
    return s


def end_stories():
    T, out = NOON, []
    s = opening('end-at-take-max'); first_turn(s)
    s.step(T + TAKE_MAX, {'clock': True}, phase='ending', do=[MIC_CLOSED], send=[END], wake=T + TAKE_MAX + END_WAIT)
    s.step(T + TAKE_MAX + 700, heard(A, last('completed', FIRST)), phase='ended', marked=False, wake=None)
    s.ends('limit', turns=1, commits=1); out.append(s)

    # 23:50 where the phone is, two hours behind UTC: the day in the mark is the phone's.
    press = T + 49800000
    midnight = press + 600000
    s = Story('end-before-day-end', 'Up early.\n', offset=-7200)
    s.step(press, {'press': True}, phase='connecting', do=[door(A)], heard=[press], marked=True, wake=press + OPEN_WAIT)
    s.step(press + 400, heard(A, started(A)), phase='listening', do=[MIC_OPEN], wake=midnight - DAY_MARGIN - END_WAIT)
    s.step(press + 500, {'frames': [[QUIET, 10], [SPEECH, 12], [QUIET, 7]]}, send=[audio(1, 29), COMMIT])
    s.step(press + 3400, heard(A, text(1, 'Late walk')), shown=[[U('Late walk')]])
    s.step(midnight - END_WAIT, {'clock': True}, phase='ending', do=[MIC_CLOSED], send=[END], wake=midnight - DAY_MARGIN)
    s.step(midnight - 1, {'clock': True}, phase='ended', do=[shut(A)], shown=[['Late walk']], saved=['Late walk'], source='spoken', heard=[press + 3400], wake=None)
    s.ends('dayEnd', heard=False, turns=1, commits=1)
    s.step(midnight + 1000, {'recover': True}, phase='recovered', marked=False)
    s.recovers('dropped'); out.append(s)

    s = opening('end-background'); first_turn(s)
    s.step(T + 4000, {'frames': [[SPEECH, 5]]}, send=[audio(30, 34)])
    s.step(T + 4500, {'background': True}, phase='ending', do=[MIC_CLOSED], send=[END], wake=T + 4500 + END_WAIT)
    s.step(T + 4600, {'frames': [[SPEECH, 3]]})
    s.step(T + 5200, heard(A, last('completed', FIRST)), phase='ended', marked=False, wake=None)
    s.ends('background', turns=1, commits=1); out.append(s)

    s = opening('end-foreground-returns'); first_turn(s)
    s.step(T + 4000, {'background': True}, phase='ending', do=[MIC_CLOSED], send=[END], wake=T + 4000 + END_WAIT)
    s.step(T + 4300, {'recover': True})
    s.step(T + 4700, heard(A, last('completed', FIRST)), phase='ended', marked=False, wake=None)
    s.ends('background', turns=1, commits=1); out.append(s)

    s = opening('press-while-ending'); first_turn(s)
    s.step(T + 4000, {'end': True}, phase='ending', do=[MIC_CLOSED], send=[END], wake=T + 4000 + END_WAIT)
    s.step(T + 4100, {'press': True})
    s.step(T + 4700, heard(A, last('completed', FIRST + ' Cold water.')), phase='ended', shown=[[FIRST + ' Cold water.']], saved=[FIRST + ' Cold water.'], marked=False, wake=None)
    s.ends('person', turns=1, commits=1); out.append(s)

    for name, given, cause in [('end-microphone-taken', 'microphoneTaken', 'microphone'), ('end-capture-failed', 'captureFailed', 'capture')]:
        s = opening(name); first_turn(s)
        s.step(T + 4000, {given: True}, phase='ending', do=[MIC_CLOSED], send=[END], wake=T + 4000 + END_WAIT)
        s.step(T + 4700, heard(A, last('completed', FIRST)), phase='ended', marked=False, wake=None)
        s.ends(cause, turns=1, commits=1); out.append(s)

    out.append(unsettled_end('end-no-ended'))

    arrived, water = FIRST + ' Cold water', FIRST + ' Cold water.'
    s = ending_take('end-lost')
    s.step(T + 6500, lost(A), phase='ended', shown=[[arrived]], saved=[arrived], heard=[T + 5800], wake=None)
    s.ends('person', heard=False, turns=2, commits=2); out.append(s)

    s = ending_take('end-ended-at-deadline')
    s.step(T + 21000, heard(A, last('completed', water)), phase='ended', do=[shut(A)], shown=[[arrived]], saved=[arrived], heard=[T + 5800], wake=None)
    s.ends('person', heard=False, turns=2, commits=2)
    s.step(T + 21100, {'recover': True}, phase='recovering', do=[read(A)], wake=T + 5800 + RECOVER_FOR)
    s.step(T + 21300, result(A, message=last('completed', water)), phase='recovered', saved=[water], marked=False, wake=None)
    s.recovers(answered=1); out.append(s)

    s = ending_take('end-provider-failed')
    s.step(T + 6800, heard(A, last('provider_failed', arrived + ' now')), phase='ended', shown=[[arrived + ' now']], saved=[arrived + ' now'], marked=False, wake=None)
    s.ends('person', 'provider_failed', turns=2, commits=2); out.append(s)

    s = opening('end-limit-inside-frames'); first_turn(s)
    s.step(T + TAKE_MAX - 500, {'frames': [[SPEECH, 10]]}, phase='ending', do=[MIC_CLOSED], send=[audio(30, 34), END], wake=T + TAKE_MAX + END_WAIT)
    s.step(T + TAKE_MAX + 700, heard(A, last('completed', FIRST)), phase='ended', marked=False, wake=None)
    s.ends('limit', turns=1, commits=1); out.append(s)

    # The take's day's end falls DAY_MARGIN before TAKE_MAX, and comes first.
    together = T + 43200000 - END_WAIT - TAKE_MAX
    s = pressed('end-day-end-shortly-before-the-limit', at=together)
    s.step(together + 400, heard(A, started(A)), phase='listening', do=[MIC_OPEN], wake=T + 43200000 - DAY_MARGIN - END_WAIT)
    s.step(together + TAKE_MAX, {'clock': True}, phase='ending', do=[MIC_CLOSED], send=[END], wake=T + 43200000 - DAY_MARGIN)
    s.step(together + TAKE_MAX + 600, heard(A, last('completed', '')), phase='ended', marked=False, wake=None)
    s.ends('dayEnd'); out.append(s)

    together = T + 43200000 - DAY_MARGIN - END_WAIT - TAKE_MAX
    s = opening('end-day-end-and-limit-together-at-the-margin', at=together)
    s.step(together + TAKE_MAX, {'clock': True}, phase='ending', do=[MIC_CLOSED], send=[END], wake=T + 43200000 - DAY_MARGIN)
    s.step(together + TAKE_MAX + 600, heard(A, last('completed', '')), phase='ended', marked=False, wake=None)
    s.ends('dayEnd'); out.append(s)

    # A take keeps to its day: its end wait's last instant is DAY_MARGIN before midnight, which covers a wake that comes late.
    day_end = T + 43200000 - DAY_MARGIN
    for late, name in [(1, 'end-wait-a-millisecond-late-at-the-days-end'), (4000, 'end-wait-four-seconds-late-at-the-days-end')]:
        press = day_end - 60000
        s = pressed(name, at=press)
        s.step(press + 400, heard(A, started(A)), phase='listening', do=[MIC_OPEN], wake=day_end - END_WAIT)
        s.step(press + 3400, heard(A, text(1, 'Late walk')), shown=[[U('Late walk')]])
        s.step(day_end - END_WAIT, {'clock': True}, phase='ending', do=[MIC_CLOSED], send=[END], wake=day_end)
        s.step(day_end + late, {'clock': True}, phase='ended', do=[shut(A)], shown=[['Late walk']], saved=['Late walk'], source='spoken',
               heard=[press + 3400], wake=None)
        s.ends('dayEnd', heard=False, turns=1); out.append(s)

    # A wake later than the margin is in the next day: the take ends there with no write, and its mark is cleared.
    press = day_end - 60000
    s = pressed('end-wait-later-than-the-margin', at=press)
    s.step(press + 400, heard(A, started(A)), phase='listening', do=[MIC_OPEN], wake=day_end - END_WAIT)
    s.step(press + 3400, heard(A, text(1, 'Late walk')), shown=[[U('Late walk')]])
    s.step(day_end - END_WAIT, {'clock': True}, phase='ending', do=[MIC_CLOSED], send=[END], wake=day_end)
    s.step(day_end + DAY_MARGIN, {'clock': True}, phase='ended', do=[shut(A)], shown=[[]], marked=False, wake=None)
    s.ends('dayEnd', heard=False, turns=1); out.append(s)

    # The phone's zone moves seven minutes ahead: the take's day's end comes nearer, and the take ends there with its words.
    midnight = T + 43200000
    press, nearer = midnight - 600000, midnight - 420000 - DAY_MARGIN
    s = pressed('zone-forward-brings-the-days-end-nearer', at=press)
    s.step(press + 400, heard(A, started(A)), phase='listening', do=[MIC_OPEN], wake=midnight - DAY_MARGIN - END_WAIT)
    s.step(press + 3400, heard(A, text(1, 'Late walk')), shown=[[U('Late walk')]])
    s.step(press + 60000, {'zone': 420}, wake=nearer - END_WAIT)
    s.step(nearer - END_WAIT, {'clock': True}, phase='ending', do=[MIC_CLOSED], send=[END], wake=nearer)
    s.step(nearer, {'clock': True}, phase='ended', do=[shut(A)], shown=[['Late walk']], saved=['Late walk'], source='spoken', heard=[press + 3400],
           wake=None)
    s.ends('dayEnd', heard=False, turns=1); out.append(s)

    # The phone's zone moves into the next day: the take ends there, `dayEnd`, its unsettled words lost, its mark cleared.
    s = opening('zone-leaves-the-takes-day-while-listening'); first_turn(s)
    s.step(T + 4450, heard(A, text(2, 'Cold')), shown=[[FIRST, U('Cold')]])
    s.step(T + 5000, {'zone': 46800}, phase='ended', do=[MIC_CLOSED, shut(A)], send=[END], shown=[[FIRST]], marked=False, wake=None)
    s.ends('dayEnd', heard=False, turns=2, commits=1); out.append(s)

    s = ending_take('zone-leaves-the-takes-day-while-ending')
    s.step(T + 7000, {'zone': 46800}, phase='ended', do=[shut(A)], shown=[[FIRST]], marked=False, wake=None)
    s.ends('person', heard=False, turns=2, commits=2); out.append(s)

    # The end wait ends at the take's day's end at the latest: a bridge's session starts after the day's end less END_WAIT
    # ended the take, so its `end` goes out fourteen seconds before midnight, and its wait is cut at the day's end.
    press = day_end - 40000
    s = pressed('end-wait-cut-at-the-days-end-after-a-bridge', at=press, calls=(A, B))
    s.step(press + 400, heard(A, started(A)), phase='listening', do=[MIC_OPEN], wake=day_end - END_WAIT)
    s.step(day_end - 30000, heard(A, turn(1, 'Walked.')), shown=[['Walked.']], saved=['Walked.'], source='spoken', heard=[day_end - 30000])
    s.step(day_end - 17000, lost(A), phase='bridging', do=[door(B), read(A)], heard=[day_end - 30000, day_end - 17000], wake=day_end - END_WAIT)
    s.step(day_end - 15000, {'clock': True}, phase='ending', do=[MIC_CLOSED], wake=day_end - 17000 + BRIDGE_WAIT)
    s.step(day_end - 9000, heard(B, started(B)), send=[END], wake=day_end)
    s.step(day_end - 8000, heard(B, text(1, 'Cold')), shown=[['Walked.'], [U('Cold')]])
    s.step(day_end - 1, {'clock': True})
    s.step(day_end, {'clock': True}, phase='ended', do=[shut(B)], shown=[['Walked.'], ['Cold']], saved=['Walked.', 'Cold'],
           heard=[day_end - 30000, day_end - 8000], wake=None)
    s.ends('dayEnd', heard=False, turns=2, bridges=1); out.append(s)

    # The zone moves ninety seconds ahead while the take is ending: its day's end comes before its end wait would, and cuts it.
    s = pressed('zone-forward-while-ending-cuts-the-end-wait', at=midnight - 100000)
    s.step(midnight - 99600, heard(A, started(A)), phase='listening', do=[MIC_OPEN], wake=midnight - DAY_MARGIN - END_WAIT)
    s.step(midnight - 99000, heard(A, turn(1, 'Walked.')), shown=[['Walked.']], saved=['Walked.'], source='spoken', heard=[midnight - 99000])
    s.step(midnight - 98000, heard(A, text(2, 'Cold')), shown=[['Walked.', U('Cold')]])
    s.step(midnight - 97000, {'end': True}, phase='ending', do=[MIC_CLOSED], send=[END], wake=midnight - 97000 + END_WAIT)
    s.step(midnight - 96000, {'zone': 90}, wake=midnight - 90000 - DAY_MARGIN)
    s.step(midnight - 94995, {'clock': True}, phase='ended', do=[shut(A)], shown=[['Walked. Cold']], saved=['Walked. Cold'], heard=[midnight - 98000],
           wake=None)
    s.ends('person', heard=False, turns=2); out.append(s)

    # Another hand changes the page, then the zone leaves the take's day: the step shows the page it is given, the one stored.
    typed = 'Up early.\n\nWalked. Typed elsewhere.'
    s = pressed('zone-leaves-the-day-after-another-hands-change', at=midnight - 100000)
    s.step(midnight - 99600, heard(A, started(A)), phase='listening', do=[MIC_OPEN], wake=midnight - DAY_MARGIN - END_WAIT)
    s.step(midnight - 99000, heard(A, turn(1, 'Walked.')), shown=[['Walked.']], saved=['Walked.'], source='spoken', heard=[midnight - 99000])
    s.step(midnight - 98000, {'changed': {'body': typed, 'source': 'spoken'}}, stored=typed)
    s.step(midnight - 97000, {'zone': 3600}, phase='ended', do=[MIC_CLOSED, shut(A)], send=[END], shown=[['Walked. Typed elsewhere.']], marked=False,
           wake=None)
    s.ends('dayEnd', heard=False, turns=1); out.append(s)

    # Undo is offered only while the phone's day is the take's: a step in the next day ends the offer, and an Undo writes nothing.
    s = late_take('undo-not-offered-in-the-next-day')
    s.ends('person', turns=1)
    s.step(T + 43200000 + 1000, {'clock': True})
    s.step(T + 43200000 + 2000, {'undo': True})
    out.append(s)

    s = ended_take('undo-ended-by-a-zone-into-the-next-day')
    s.step(T + 9000, {'zone': 46800})
    s.step(T + 9500, {'zone': 0})
    s.step(T + 10000, {'undo': True})
    out.append(s)

    s = opening('cut-completed-unasked'); first_turn(s)
    s.step(T + 9000, heard(A, last('completed', FIRST)), phase='ended', do=[MIC_CLOSED], marked=False, wake=None)
    s.ends('service', turns=1, commits=1); out.append(s)

    s = ended_take('end-undo')
    s.step(T + 9000, {'undo': True}, shown=[[]], saved=[], source='typed')
    s.step(T + 9500, {'undo': True})
    out.append(s)

    s = unsettled_end('end-undo-mark-standing')
    s.step(T + 25000, {'undo': True}, shown=[[]], saved=[], source='typed', marked=False)
    out.append(s)

    typed = placed('Up early.\n', [FIRST]) + ' And home.'
    s = ended_take('end-undo-after-typing')
    s.step(T + 9000, {'changed': {'body': typed, 'source': 'spoken'}}, stored=typed)
    s.step(T + 12000, {'undo': True})
    out.append(s)

    for name, key, at in [('cut-idle', 'idle', T + 184000), ('cut-funding-required', 'funding_required', T + 60000), ('cut-paused', 'paused', T + 9000),
                          ('cut-restarting', 'restarting', T + 9000), ('cut-unnamed', 'session_limit', T + 9000),
                          ('failed-accounting-unavailable', 'accounting_unavailable', T + 60000), ('failed-invalid-request', 'invalid_request', T + 9000)]:
        s = opening(name); first_turn(s)
        s.step(at, heard(A, last(key, FIRST)), phase='ended', do=[MIC_CLOSED], marked=False, wake=None)
        s.ends('service', key, turns=1, commits=1); out.append(s)

    s = opening('cut-subject-exhausted'); first_turn(s); second_words(s)
    s.step(T + 60000, heard(A, last('subject_exhausted', FIRST + ' Cold water.')), phase='ended', do=[MIC_CLOSED], shown=[[FIRST + ' Cold water.']], saved=[FIRST + ' Cold water.'], marked=False, wake=None)
    s.ends('service', 'subject_exhausted', turns=2, commits=1); out.append(s)

    s = opening('defect-unreadable'); first_turn(s); second_words(s)
    s.step(T + 4500, {'unreadable': {'callId': A}}, phase='ended', do=[MIC_CLOSED, shut(A)], shown=[[FIRST + ' Cold']], saved=[FIRST + ' Cold'], heard=[T + 4450], wake=None)
    s.ends('defect', heard=False, turns=2, commits=1); out.append(s)

    s = opening('defect-started-twice')
    s.step(T + 600, heard(A, started(A)), phase='ended', do=[MIC_CLOSED, shut(A)], heard=[T + 600], wake=None)
    s.ends('defect', heard=False); out.append(s)

    s = late_take('undo-after-refused-press')
    s.step(T + 43200000 - END_WAIT, {'press': True})
    s.ends('dayEnd', heard=False)
    s.step(T + 43200000 - END_WAIT + 1000, {'undo': True}, shown=[[]], saved=[], source='typed')
    out.append(s)

    s = opening('undo-after-press-on-a-full-page', 'a' * 131060)
    s.step(T + 3900, heard(A, turn(1, 'Walked on.')), shown=[['Walked on.']], saved=['Walked on.'], source='spoken', heard=[T + 3900])
    s.step(T + 4500, heard(A, last('completed', 'Walked on.')), phase='ended', do=[MIC_CLOSED], marked=False, wake=None)
    s.step(T + 9000, {'press': True})
    s.ends('pageFull', heard=False)
    s.step(T + 9500, {'undo': True}, shown=[[]], saved=[], source='typed')
    out.append(s)

    typed = placed('Up early.\n', [FIRST]) + ' And home.'
    s = late_take('late-message-after-refused-press')
    s.step(T + 43200000 - 50000, {'changed': {'body': typed, 'source': 'spoken'}}, stored=typed)
    s.begins(())
    s.step(T + 43200000 - END_WAIT, {'press': True})
    s.ends('dayEnd', heard=False)
    s.step(T + 43200000 - END_WAIT + 10, lost(A))
    s.step(T + 43200000 - END_WAIT + 1000, {'undo': True})
    out.append(s)

    s = ending_take('undo-at-the-end-wait')
    s.step(T + 21000, {'undo': True}, phase='ended', do=[shut(A)], shown=[[]], saved=[], source='typed', marked=False, wake=None)
    s.ends('person', heard=False, turns=2, commits=2); out.append(s)

    s = pressed('undo-after-refused-take', ' \n')
    s.step(T + 300, {'unopened': {'callId': A, 'code': 'offline'}}, phase='ended', marked=False, wake=None)
    s.ends('refused', 'offline', heard=False)
    s.step(T + 9500, {'undo': True})
    out.append(s)

    s = pressed('undo-after-end-while-connecting', ' \n')
    s.step(T + 200, {'end': True}, phase='ended', do=[shut(A)], marked=False, wake=None)
    s.ends('person', heard=False)
    s.step(T + 9500, {'undo': True})
    out.append(s)

    s = opening('undo-after-a-take-that-wrote-nothing', ' \n')
    s.step(T + 1000, {'end': True}, phase='ending', do=[MIC_CLOSED], send=[END], wake=T + 1000 + END_WAIT)
    s.step(T + 1600, heard(A, last('completed', '')), phase='ended', marked=False, wake=None)
    s.ends('person')
    s.step(T + 9500, {'undo': True})
    out.append(s)

    s = opening('frames-empty-at-the-limit')
    s.step(T + TAKE_MAX, {'frames': []}, phase='ending', do=[MIC_CLOSED], send=[END], wake=T + TAKE_MAX + END_WAIT)
    out.append(s)

    s = pressed('press-in-the-step-its-wait-ends', calls=(A, B))
    s.begins((B,))
    s.step(T + OPEN_WAIT, {'press': True}, phase='connecting', do=[shut(A), door(B)], heard=[T + OPEN_WAIT], wake=T + 2 * OPEN_WAIT)
    out.append(s)

    s = opening('end-wait-past-a-late-wake'); first_turn(s)
    s.step(T + TAKE_MAX + END_WAIT + 500, {'clock': True}, phase='ended', do=[MIC_CLOSED, shut(A)], send=[END], heard=[T + 3900], wake=None)
    s.ends('limit', heard=False, turns=1, commits=1); out.append(s)

    # A save that did not commit: the store's word, and the page and the mark it holds.
    s = opening('unsaved-turn-then-next-turn'); first_turn(s)
    s.step(T + 5900, heard(A, turn(2, 'Cold water.')), shown=[[FIRST, 'Cold water.']], saved=[FIRST + ' Cold water.'], heard=[T + 5900])
    s.unsaved(T + 6000, shown=[[FIRST, U('Cold water.')]], saved=[FIRST], heard=[T + 3900])
    s.step(T + 7900, heard(A, turn(3, 'Tea first.')), shown=[[FIRST, 'Cold water.', 'Tea first.']], saved=[FIRST + ' Cold water. Tea first.'], heard=[T + 7900])
    out.append(s)

    # The same of the last words of a session that failed and was bridged: they are one run, unsettled until a save lands.
    # Its connection closes after its last message, which is no loss.
    cold = FIRST + ' Cold'
    s = opening('unsaved-last-words-of-a-bridged-session', calls=(A, B)); first_turn(s); second_words(s)
    s.step(T + 4500, heard(A, last('provider_failed', cold)), phase='bridging', do=[door(B)], shown=[[cold], []], saved=[cold], heard=[T + 4500, T + 4500],
           wake=T + 4500 + BRIDGE_WAIT)
    s.unsaved(T + 4600, shown=[[U(cold)], []], saved=[FIRST], heard=[T + 3900])
    s.step(T + 4650, lost(A))
    s.step(T + 5200, heard(B, started(B)), phase='listening', wake=T + TAKE_MAX)
    s.step(T + 8600, heard(B, turn(1, 'Tea first.')), shown=[[cold], ['Tea first.']], saved=[cold, 'Tea first.'], heard=[T + 4500, T + 8600])
    out.append(s)

    s = ending_take('unsaved-last-save-of-an-ended-take')
    s.step(T + 6800, heard(A, last('completed', FIRST + ' Cold water.')), phase='ended', shown=[[FIRST + ' Cold water.']], saved=[FIRST + ' Cold water.'],
           marked=False, wake=None)
    s.ends('person', turns=2, commits=2)
    s.unsaved(T + 6900, shown=[[FIRST]], saved=[FIRST], heard=[T + 3900], marked=True)
    s.step(T + 9000, {'undo': True}, shown=[[]], saved=[], source='typed', marked=False)
    out.append(s)

    typed = placed('Up early.\n', [FIRST]) + ' And home.'
    s = ended_take('undo-refused-by-another-hand')
    s.step(T + 9000, {'undo': True}, shown=[[]], saved=[], source='typed')
    s.unsaved(T + 9100, shown=[[FIRST + ' And home.']], stored=typed, source='spoken')
    s.step(T + 9500, {'undo': True})
    out.append(s)

    s = ended_take('undo-not-saved-then-again')
    s.step(T + 9000, {'undo': True}, shown=[[]], saved=[], source='typed')
    s.unsaved(T + 9100, shown=[[FIRST]], saved=[FIRST], source='spoken')
    s.step(T + 9500, {'undo': True}, shown=[[]], saved=[], source='typed')
    out.append(s)

    # A press that began another take withdrew the Undo, which no save gave it: the store's word on the press's mark leaves it withdrawn.
    s = ended_take('unsaved-press-keeps-undo-withdrawn')
    s.given['callIds'] = [A, B]
    s.begins((B,))
    s.step(T + 9000, {'press': True}, phase='connecting', do=[door(B)], heard=[T + 9000], marked=True, wake=T + 9000 + OPEN_WAIT)
    s.unsaved(T + 9100, marked=False)
    s.step(T + 9200, {'undo': True})
    s.step(T + 9400, heard(B, started(B)), phase='listening', do=[MIC_OPEN], wake=T + 9000 + TAKE_MAX)
    s.step(T + 9900, heard(B, turn(1, 'Tea first.')), shown=[['Tea first.']], saved=['Tea first.'], heard=[T + 9900], marked=True)
    s.end = None; out.append(s)

    # A press in the step of the end wait's save, which did not land: the take has saved no page, so it reads its head again
    # from the page the store holds, and its bridge's mark gives that page's length and digest.
    s = ending_take('unsaved-press-takes-its-head-from-the-stored-page')
    s.given['callIds'] = [A, B, C]
    landed_page, landed_mark = s.stored, copy.deepcopy(s.mark)
    s.stored, s.source = placed(s.before, [FIRST + ' Cold water']), 'spoken'
    s.begins((B,))
    s.step(T + 21000, {'press': True}, phase='connecting', do=[shut(A), door(B)], heard=[T + 21000], marked=True, wake=T + 21000 + OPEN_WAIT)
    s.stored, s.mark = landed_page, landed_mark
    s.begins((B,))
    s.unsaved(T + 21050)
    s.step(T + 21400, heard(B, started(B)), phase='listening', do=[MIC_OPEN], wake=T + 21000 + TAKE_MAX)
    s.calls = [B, C]
    s.step(T + 22000, lost(B), phase='bridging', do=[door(C), read(B)], heard=[T + 21400, T + 22000], marked=True, wake=T + 22000 + BRIDGE_WAIT)
    out.append(s)

    # A step's two saves, the end wait's and an Undo's, of which only the first landed: the Undo guards on the page that landed.
    s = ending_take('unsaved-only-the-end-waits-save-landed')
    s.step(T + 21000, {'undo': True}, phase='ended', do=[shut(A)], shown=[[]], saved=[], source='typed', marked=False, wake=None)
    s.ends('person', heard=False, turns=2, commits=2)
    s.unsaved(T + 21100, shown=[[FIRST + ' Cold water']], saved=[FIRST + ' Cold water'], source='spoken', heard=[T + 5800], marked=True)
    s.step(T + 21500, {'undo': True}, shown=[[]], saved=[], source='typed', marked=False)
    out.append(s)

    # Another hand's page, shown after the store refused an Undo, is no passage of the take's, on a page that had no head.
    s = opening('unsaved-another-hands-page-is-not-the-takes', None)
    first_turn(s)
    s.step(T + 4000, {'end': True}, phase='ending', do=[MIC_CLOSED], send=[END], wake=T + 4000 + END_WAIT)
    s.step(T + 4700, heard(A, last('completed', FIRST)), phase='ended', marked=False, wake=None)
    s.ends('person', turns=1, commits=1)
    s.step(T + 9000, {'undo': True}, shown=[[]], saved=[], source='typed')
    s.unsaved(T + 9100, shown=[['Typed elsewhere.']], stored='Typed elsewhere.', source='typed')
    s.step(T + 9500, {'undo': True})
    out.append(s)

    # An Undo another hand refused stays spent, even once the page is again the text the take saved.
    took = placed('Up early.\n', [FIRST])
    s = ended_take('undo-refused-stays-spent-when-the-page-returns')
    s.step(T + 9000, {'undo': True}, shown=[[]], saved=[], source='typed')
    s.unsaved(T + 9100, shown=[[FIRST + ' And home.']], stored=typed, source='spoken')
    s.step(T + 9300, {'changed': {'body': took, 'source': 'spoken'}}, stored=took)
    s.step(T + 9500, {'undo': True})
    out.append(s)

    # A passage that emptied leaves the page as the take found it: Undo is not offered, and the mark a lost session holds
    # stands until its recovery writes; then Undo is offered.
    s = opening('undo-after-the-passage-emptied', calls=(A, B))
    s.step(T + 1000, lost(A), phase='bridging', do=[door(B), read(A)], heard=[T + 400, T + 1000], wake=T + 1000 + BRIDGE_WAIT)
    s.step(T + 1500, heard(B, started(B)), phase='listening', wake=T + TAKE_MAX)
    s.step(T + 3900, heard(B, turn(1, FIRST)), shown=[[], [FIRST]], saved=['', FIRST], source='spoken', heard=[T + 400, T + 3900])
    s.step(T + 4000, {'end': True}, phase='ending', do=[MIC_CLOSED], send=[END], wake=T + 4000 + END_WAIT)
    s.step(T + 4700, heard(B, last('completed', '  ')), phase='ended', shown=[[], []], saved=[], source='typed', heard=[T + 400, T + 4700], wake=None)
    s.ends('person', turns=1, bridges=1)
    s.step(T + 9000, {'undo': True})
    s.step(T + 10000, {'recover': True}, phase='recovering', do=[read(A), read(B)], wake=T + 400 + RECOVER_FOR)
    s.step(T + 10200, result(A, message=last('went_away', 'Then out.')), saved=['Then out.', ''], source='spoken', wake=T + 4700 + RECOVER_FOR)
    s.step(T + 10300, result(B, message=last('completed', '  ')), phase='recovered', marked=False, wake=None)
    s.recovers(answered=2)
    s.step(T + 11000, {'undo': True}, saved=[], source='typed')
    out.append(s)
    return out


# A take with one settled turn and a second begun, whose connection is then lost.
def bridged(name, calls=(A, B)):
    T = NOON
    s = opening(name, calls=calls); first_turn(s); second_words(s)
    s.step(T + 4500, lost(A), phase='bridging', do=[door(B), read(A)], heard=[T + 4450, T + 4500], wake=T + 4500 + BRIDGE_WAIT)
    return s


# A bridged take the person ends before the new session starts: its `ended` comes, the lost session's result does not,
# and a recovery begins from the mark that stayed.
def ended_meanwhile(name):
    T, cold = NOON, FIRST + ' Cold'
    s = bridged(name)
    s.step(T + 4600, result(A, code='conflict'), wake=T + 9600)
    s.step(T + 4700, {'frames': [[QUIET, 10], [SPEECH, 12]]})
    s.step(T + 6900, {'end': True}, phase='ending', do=[MIC_CLOSED])
    s.step(T + 7500, heard(B, started(B)), send=[audio(35, 56), END])
    s.step(T + 8300, heard(B, last('completed', 'Tea first.')), phase='ended', shown=[[cold], ['Tea first.']], saved=[cold, 'Tea first.'], heard=[T + 4450, T + 8300], wake=None)
    s.ends('person', turns=2, commits=1, bridges=1)
    s.step(T + 8400, {'recover': True}, phase='recovering', do=[read(A), read(B)], wake=T + 4450 + RECOVER_FOR)
    return s


def bridge_stories():
    T, out = NOON, []
    cold, water = FIRST + ' Cold', FIRST + ' Cold water.'
    s = bridged('bridge-lost')
    s.step(T + 4600, result(A, code='conflict'), wake=T + 9600)
    s.step(T + 4700, {'frames': [[QUIET, 10], [SPEECH, 12], [QUIET, 7]]})
    s.step(T + 7600, heard(B, started(B)), phase='listening', send=[audio(35, 63), COMMIT])
    s.step(T + 7700, heard(A, text(2, ' water')))
    s.step(T + 7800, {'frames': [[SPEECH, 3]]}, send=[audio(64, 66)])
    s.step(T + 8200, heard(B, text(1, 'Tea first')), shown=[[FIRST, U('Cold')], [U('Tea first')]])
    s.step(T + 8500, heard(B, turn(1, 'Tea first.')), shown=[[FIRST, U('Cold')], ['Tea first.']], saved=[FIRST, 'Tea first.'], heard=[T + 4450, T + 8500])
    out.append(s)

    s = opening('bridge-provider-failed', calls=(A, B)); first_turn(s); second_words(s)
    s.step(T + 4500, heard(A, last('provider_failed', cold)), phase='bridging', do=[door(B)], shown=[[cold], []], saved=[cold], heard=[T + 4500, T + 4500], wake=T + 4500 + BRIDGE_WAIT)
    s.step(T + 5200, heard(B, started(B)), phase='listening', wake=T + TAKE_MAX)
    s.step(T + 5300, {'frames': [[QUIET, 10], [SPEECH, 12], [QUIET, 7]]}, send=[audio(35, 63), COMMIT])
    s.step(T + 8600, heard(B, turn(1, 'Tea first.')), shown=[[cold], ['Tea first.']], saved=[cold, 'Tea first.'], heard=[T + 4500, T + 8600])
    s.step(T + 9000, {'end': True}, phase='ending', do=[MIC_CLOSED], send=[END], wake=T + 9000 + END_WAIT)
    s.step(T + 9600, heard(B, last('completed', 'Tea first.')), phase='ended', marked=False, wake=None)
    s.ends('person', turns=3, commits=2, bridges=1); out.append(s)

    s = bridged('bridge-pause-in-kept')
    s.step(T + 4550, result(A, code='conflict'), wake=T + 9550)
    s.step(T + 4600, {'frames': [[QUIET, 10], [SPEECH, 12], [QUIET, 7], [SPEECH, 11], [QUIET, 7]]})
    s.step(T + 9300, heard(B, started(B)), phase='listening', send=[audio(35, 63), COMMIT, audio(64, 81), COMMIT])
    out.append(s)

    s = bridged('bridge-concurrency-retry')
    s.step(T + 4600, result(A, code='conflict'), wake=T + 9600)
    s.step(T + 4800, heard(B, refusal('concurrency_exhausted')), wake=T + 4800 + BRIDGE_RETRY)
    s.step(T + 4900, {'frames': [[QUIET, 10]]})
    s.step(T + 6800, {'clock': True}, do=[door(B)], wake=T + 9600)
    s.step(T + 7000, heard(B, refusal('concurrency_exhausted')), wake=T + 7000 + BRIDGE_RETRY)
    s.step(T + 9000, {'clock': True}, do=[door(B)], wake=T + 9600)
    s.step(T + 9400, heard(B, started(B)), phase='listening', send=[audio(35, 44)])
    out.append(s)

    s = bridged('bridge-retry-past-wait')
    s.step(T + 13000, heard(B, refusal('concurrency_exhausted')))
    s.step(T + 14500, {'clock': True}, phase='ended', do=[MIC_CLOSED], shown=[[cold], []], saved=[cold], heard=[T + 4450, T + 13000], wake=None)
    s.ends('bridge', 'concurrency_exhausted', heard=False, turns=2, commits=1, bridges=1); out.append(s)

    s = ended_meanwhile('bridge-ended-meanwhile')
    s.step(T + 8600, result(B, message=last('completed', 'Tea first.')))
    s.step(T + 8700, result(A, message=last('went_away', water)), phase='recovered', saved=[water, 'Tea first.'], marked=False, wake=None)
    s.recovers(answered=2); out.append(s)

    s = ended_meanwhile('undo-during-recovery')
    s.step(T + 8700, result(A, message=last('went_away', water)), saved=[water, 'Tea first.'], wake=T + 8300 + RECOVER_FOR)
    s.step(T + 9500, {'undo': True}, phase='recovered', saved=[], source='typed', marked=False, wake=None)
    s.recovers('undo', answered=1)
    s.step(T + 9600, result(B, message=last('completed', 'Tea first.')))
    out.append(s)

    s = bridged('bridge-ended-then-lost', calls=(A, B, C))
    s.step(T + 4700, {'frames': [[QUIET, 10]]})
    s.step(T + 5800, {'end': True}, phase='ending', do=[MIC_CLOSED])
    s.step(T + 6000, lost(B), do=[door(C), read(B)], heard=[T + 4450, T + 4500, T + 6000])
    s.step(T + 6500, heard(C, started(C)), send=[audio(35, 44), END], wake=T + 6500 + END_WAIT)
    s.step(T + 7200, heard(C, last('completed', '')), phase='ended', shown=[[cold], [], []], saved=[cold], heard=[T + 4450, T + 4500, T + 7200], wake=None)
    s.ends('person', turns=2, commits=1, bridges=2); out.append(s)

    s = bridged('bridge-microphone-taken')
    s.step(T + 4700, {'frames': [[QUIET, 10]]})
    s.step(T + 5800, {'microphoneTaken': True}, phase='ending', do=[MIC_CLOSED])
    s.step(T + 6500, heard(B, started(B)), send=[audio(35, 44), END], wake=T + 6500 + END_WAIT)
    s.step(T + 7200, heard(B, last('completed', '')), phase='ended', shown=[[cold], []], saved=[cold], heard=[T + 4450, T + 7200], wake=None)
    s.ends('microphone', turns=2, commits=1, bridges=1); out.append(s)

    s = bridged('bridge-background')
    s.step(T + 4700, {'frames': [[QUIET, 10]]})
    s.step(T + 5800, {'background': True}, phase='ended', do=[MIC_CLOSED, shut(B)], shown=[[cold], []], saved=[cold], heard=[T + 4450, T + 4500], wake=None)
    s.ends('background', heard=False, turns=2, commits=1, bridges=1); out.append(s)

    s = bridged('bridge-background-retry-pending')
    s.step(T + 4800, heard(B, refusal('concurrency_exhausted')), wake=T + 4800 + BRIDGE_RETRY)
    s.step(T + 5500, {'background': True}, phase='ended', do=[MIC_CLOSED], shown=[[cold], []], saved=[cold], heard=[T + 4450, T + 4800], wake=None)
    s.ends('background', heard=False, turns=2, commits=1, bridges=1); out.append(s)

    s = bridged('bridge-ended-then-background')
    s.step(T + 4700, {'frames': [[QUIET, 10]]})
    s.step(T + 5800, {'end': True}, phase='ending', do=[MIC_CLOSED])
    s.step(T + 6000, {'background': True}, phase='ended', do=[shut(B)], shown=[[cold], []], saved=[cold], heard=[T + 4450, T + 4500], wake=None)
    s.ends('person', heard=False, turns=2, commits=1, bridges=1); out.append(s)

    s = bridged('bridge-ended-then-wait')
    s.step(T + 5800, {'end': True}, phase='ending', do=[MIC_CLOSED])
    s.step(T + 13000, heard(B, refusal('concurrency_exhausted')))
    s.step(T + 14500, {'clock': True}, phase='ended', shown=[[cold], []], saved=[cold], heard=[T + 4450, T + 13000], wake=None)
    s.ends('person', 'concurrency_exhausted', heard=False, turns=2, commits=1, bridges=1); out.append(s)

    s = bridged('bridge-retry-unanswered')
    s.step(T + 4800, heard(B, refusal('concurrency_exhausted')), wake=T + 4800 + BRIDGE_RETRY)
    s.step(T + 6800, {'clock': True}, do=[door(B)], wake=T + 4500 + BRIDGE_WAIT)
    s.step(T + 14500, {'clock': True}, phase='ended', do=[MIC_CLOSED, shut(B)], shown=[[cold], []], saved=[cold], heard=[T + 4450, T + 4800], wake=None)
    s.ends('bridge', heard=False, turns=2, commits=1, bridges=1); out.append(s)

    s = bridged('bridge-no-started')
    s.step(T + 4600, result(A, code='conflict'), wake=T + 9600)
    s.step(T + 4700, {'frames': [[QUIET, 10]]})
    s.step(T + 9600, {'clock': True}, do=[read(A)], wake=T + 14500)
    s.step(T + 9700, result(A, code='conflict'))
    s.step(T + 14500, {'clock': True}, phase='ended', do=[MIC_CLOSED, shut(B)], shown=[[cold], []], saved=[cold], heard=[T + 4450, T + 4500], wake=None)
    s.ends('bridge', heard=False, turns=2, commits=1, bridges=1); out.append(s)

    # The lost session has answered and the refused one has nothing to say, so the mark goes with the take.
    s = bridged('bridge-refused')
    s.step(T + 4700, result(A, message=last('went_away', water)), shown=[[water], []], saved=[water], heard=[T + 4450, T + 4500])
    s.step(T + 4800, heard(B, refusal('accounting_unavailable')), phase='ended', do=[MIC_CLOSED], marked=False, wake=None)
    s.ends('bridge', 'accounting_unavailable', heard=False, turns=2, commits=1, bridges=1); out.append(s)

    s = bridged('bridge-result-replaces')
    s.step(T + 5000, heard(B, started(B)), phase='listening', wake=T + TAKE_MAX)
    s.step(T + 5100, result(A, code='conflict'), wake=T + 10100)
    s.step(T + 10100, {'clock': True}, do=[read(A)], wake=T + TAKE_MAX)
    s.step(T + 10200, result(A, message=last('went_away', water)), shown=[[water], []], saved=[water], heard=[T + 4450, T + 5000])
    s.step(T + 10500, {'end': True}, phase='ending', do=[MIC_CLOSED], send=[END], wake=T + 10500 + END_WAIT)
    s.step(T + 11200, heard(B, last('completed', '')), phase='ended', marked=False, wake=None)
    s.ends('person', turns=2, commits=1, bridges=1); out.append(s)

    s = bridged('bridge-result-gone')
    s.step(T + 5000, heard(B, started(B)), phase='listening', wake=T + TAKE_MAX)
    s.step(T + 5100, result(A, code='result_gone'), wake=T + 10100)
    s.step(T + 10100, {'clock': True}, do=[read(A)], wake=T + TAKE_MAX)
    s.step(T + 10200, result(A, code='result_gone'), shown=[[cold], []], saved=[cold], heard=[T + 4450, T + 5000])
    out.append(s)

    s = bridged('bridge-result-unknown')
    s.step(T + 5000, heard(B, started(B)), phase='listening', wake=T + TAKE_MAX)
    s.step(T + 5100, result(A, code='call_unknown'), shown=[[cold], []], saved=[cold], heard=[T + 4450, T + 5000])
    s.step(T + 5500, {'end': True}, phase='ending', do=[MIC_CLOSED], send=[END], wake=T + 5500 + END_WAIT)
    s.step(T + 6100, heard(B, last('completed', '')), phase='ended', marked=False, wake=None)
    s.ends('person', turns=2, commits=1, bridges=1); out.append(s)

    s = bridged('bridge-lost-again', calls=(A, B, C))
    s.step(T + 5000, lost(B), do=[door(C), read(B)], heard=[T + 4450, T + 4500, T + 5000])
    s.step(T + 5600, heard(C, started(C)), phase='listening', wake=T + TAKE_MAX)
    out.append(s)

    s = opening('bridge-max', calls=(A, B, C, D)); first_turn(s)
    s.step(T + 4000, lost(A), phase='bridging', do=[door(B), read(A)], heard=[T + 3900, T + 4000], wake=T + 4000 + BRIDGE_WAIT)
    s.step(T + 4300, heard(B, started(B)), phase='listening', wake=T + TAKE_MAX)
    s.step(T + 4600, lost(B), phase='bridging', do=[door(C), read(B)], heard=[T + 3900, T + 4300, T + 4600], wake=T + 4600 + BRIDGE_WAIT)
    s.step(T + 4900, heard(C, started(C)), phase='listening', wake=T + TAKE_MAX)
    s.step(T + 5200, lost(C), phase='bridging', do=[door(D), read(C)], heard=[T + 3900, T + 4300, T + 4900, T + 5200], wake=T + 5200 + BRIDGE_WAIT)
    s.step(T + 5500, heard(D, started(D)), phase='listening', wake=T + TAKE_MAX)
    s.step(T + 5800, lost(D), phase='ended', do=[MIC_CLOSED], heard=[T + 3900, T + 4300, T + 4900, T + 5500], wake=None)
    s.ends('bridge', heard=False, turns=1, commits=1, bridges=3); out.append(s)

    s = opening('bridge-max-while-ending', calls=(A, B, C, D)); first_turn(s)
    s.step(T + 4000, lost(A), phase='bridging', do=[door(B), read(A)], heard=[T + 3900, T + 4000], wake=T + 4000 + BRIDGE_WAIT)
    s.step(T + 4300, heard(B, started(B)), phase='listening', wake=T + TAKE_MAX)
    s.step(T + 4600, lost(B), phase='bridging', do=[door(C), read(B)], heard=[T + 3900, T + 4300, T + 4600], wake=T + 4600 + BRIDGE_WAIT)
    s.step(T + 4900, heard(C, started(C)), phase='listening', wake=T + TAKE_MAX)
    s.step(T + 5200, lost(C), phase='bridging', do=[door(D), read(C)], heard=[T + 3900, T + 4300, T + 4900, T + 5200], wake=T + 5200 + BRIDGE_WAIT)
    s.step(T + 5400, {'end': True}, phase='ending', do=[MIC_CLOSED])
    s.step(T + 5600, lost(D), phase='ended', heard=[T + 3900, T + 4300, T + 4900, T + 5200], wake=None)
    s.ends('person', heard=False, turns=1, commits=1, bridges=3); out.append(s)

    s = bridged('bridge-retry-and-background-one-step')
    s.step(T + 12000, heard(B, refusal('concurrency_exhausted')), wake=T + 12000 + BRIDGE_RETRY)
    s.step(T + 14005, {'background': True}, phase='ended', do=[MIC_CLOSED], shown=[[cold], []], saved=[cold], heard=[T + 4450, T + 12000], wake=None)
    s.ends('background', heard=False, turns=2, commits=1, bridges=1); out.append(s)

    s = pressed('frames-while-closed', calls=(A, B))
    s.step(T + 100, {'frames': [[SPEECH, 3]]})
    s.step(T + 400, heard(A, started(A)), phase='listening', do=[MIC_OPEN], wake=T + TAKE_MAX)
    s.step(T + 500, {'frames': [[QUIET, 10], [SPEECH, 12], [QUIET, 7]]}, send=[audio(1, 29), COMMIT])
    s.step(T + 3900, heard(A, turn(1, FIRST)), shown=[[FIRST]], saved=[FIRST], source='spoken', heard=[T + 3900])
    s.step(T + 4000, lost(A), phase='bridging', do=[door(B), read(A)], heard=[T + 3900, T + 4000], wake=T + 4000 + BRIDGE_WAIT)
    s.step(T + 4100, {'frames': [[QUIET, 10]]})
    s.step(T + 5100, {'end': True}, phase='ending', do=[MIC_CLOSED])
    s.step(T + 5200, {'frames': [[SPEECH, 4]]})
    s.step(T + 5600, heard(B, started(B)), send=[audio(30, 39), END], wake=T + 5600 + END_WAIT)
    s.step(T + 6200, heard(B, last('completed', '')), phase='ended', shown=[[FIRST], []], saved=[FIRST], heard=[T + 3900, T + 6200], wake=None)
    s.ends('person', turns=1, commits=1, bridges=1); out.append(s)
    return out


def recovery_stories():
    T, R, out = NOON, NOON + 60000, []
    before, water, expiry = 'Up early.\n', FIRST + ' Cold water.', NOON + 5800 + RECOVER_FOR
    # Another hand's edit of the same length while the take's own recovery reads: the mark still fits that page, but it is not the
    # take's, so the recovery's page lights no passage, and neither the answer nor Undo writes.
    edited = placed(before, [FIRST + ' Warm water'])
    s = unsettled_end('recovery-under-another-hands-edit-of-the-same-length')
    s.step(T + 21100, {'recover': True}, phase='recovering', do=[read(A)], wake=expiry)
    s.step(T + 21200, {'changed': {'body': edited, 'source': 'spoken'}}, stored=edited)
    s.step(T + 21300, result(A, message=last('went_away', water)), phase='recovered', marked=False, wake=None)
    s.recovers(answered=1)
    s.step(T + 21400, {'undo': True})
    out.append(s)

    s = unsettled_end('recover-after-unsettled-end')
    s.step(T + 21100, {'recover': True}, phase='recovering', do=[read(A)], wake=expiry)
    s.step(T + 21300, result(A, code='conflict'), wake=T + 21300 + RESULT_POLL)
    s.step(T + 26300, {'clock': True}, do=[read(A)], wake=expiry)
    s.step(T + 26500, result(A, message=last('went_away', water)), phase='recovered', saved=[water], marked=False, wake=None)
    s.recovers(answered=1); out.append(s)

    s = Story.found('recover-result-replaces', before, [FIRST], [T + 5800])
    s.step(R, {'recover': True}, phase='recovering', do=[read(A)], wake=expiry)
    s.step(R + 200, result(A, message=last('went_away', water)), phase='recovered', saved=[water], marked=False, wake=None)
    s.recovers(answered=1); out.append(s)

    s = Story.found('recover-nothing-saved', before, [], [T + 400], source='typed')
    s.step(R, {'recover': True}, phase='recovering', do=[read(A)], wake=T + 400 + RECOVER_FOR)
    s.step(R + 200, result(A, message=last('went_away', FIRST)), phase='recovered', saved=[FIRST], source='spoken', marked=False, wake=None)
    s.recovers(answered=1); out.append(s)

    s = Story.found('recover-two-sessions', before, [FIRST, 'Tea first'], [T + 4450, T + 8200], calls=(A, B))
    s.step(R, {'recover': True}, phase='recovering', do=[read(A), read(B)], wake=T + 4450 + RECOVER_FOR)
    s.step(R + 200, result(B, message=last('went_away', 'Tea first. Then out.')), saved=[FIRST, 'Tea first. Then out.'])
    s.step(R + 300, result(A, code='result_gone'), wake=R + 300 + RESULT_POLL)
    s.step(R + 5300, {'clock': True}, do=[read(A)], wake=T + 4450 + RECOVER_FOR)
    s.step(R + 5400, result(A, code='result_gone'), phase='recovered', marked=False, wake=None)
    s.recovers(answered=1); out.append(s)

    s = Story.found('recover-gone-keeps', before, [FIRST], [T + 5800])
    s.step(R, {'recover': True}, phase='recovering', do=[read(A)], wake=expiry)
    s.step(R + 200, result(A, code='result_gone'), wake=R + 200 + RESULT_POLL)
    s.step(R + 5200, {'clock': True}, do=[read(A)], wake=expiry)
    s.step(R + 5400, result(A, code='result_gone'), phase='recovered', marked=False, wake=None)
    s.recovers(); out.append(s)

    s = Story.found('recover-unknown-keeps', before, [FIRST], [T + 5800])
    s.step(R, {'recover': True}, phase='recovering', do=[read(A)], wake=expiry)
    s.step(R + 200, result(A, code='call_unknown'), phase='recovered', marked=False, wake=None)
    s.recovers(); out.append(s)

    s = Story.found('recover-page-changed', before, [FIRST], [T + 5800], stored=placed(before, [FIRST]) + '\n\nAnd home by dark.')
    s.step(R, {'recover': True}, phase='recovering', do=[read(A)], wake=expiry)
    s.step(R + 200, result(A, message=last('went_away', water)), phase='recovered', marked=False, wake=None)
    s.recovers(answered=1); out.append(s)

    s = Story.found('recover-same-length-edit', before, ['Walked to the rivet.'], [T + 5800], stored=placed(before, [FIRST]))
    s.step(R, {'recover': True}, phase='recovering', do=[read(A)], wake=expiry)
    s.step(R + 200, result(A, message=last('went_away', 'Walked to the rivet. Cold water.')), phase='recovered', marked=False, wake=None)
    s.recovers(answered=1); out.append(s)

    typed = placed(before, [FIRST]) + ' And home.'
    s = Story.found('recover-changed-meanwhile', before, [FIRST], [T + 5800])
    s.step(R, {'recover': True}, phase='recovering', do=[read(A)], wake=expiry)
    s.step(R + 100, {'changed': {'body': typed, 'source': 'spoken'}}, stored=typed)
    s.step(R + 200, result(A, message=last('went_away', water)), phase='recovered', marked=False, wake=None)
    s.recovers(answered=1); out.append(s)

    s = Story.found('recover-still-open', before, [FIRST], [T + 5800])
    s.step(R, {'recover': True}, phase='recovering', do=[read(A)], wake=expiry)
    s.step(R + 100, result(A, code='conflict'), wake=R + 100 + RESULT_POLL)
    s.step(R + 5100, {'clock': True}, do=[read(A)], wake=expiry)
    s.step(R + 5200, result(A, unread=True), wake=R + 5200 + RESULT_POLL)
    s.step(R + 10200, {'clock': True}, do=[read(A)], wake=expiry)
    s.step(R + 10300, result(A, message=last('went_away', water)), phase='recovered', saved=[water], marked=False, wake=None)
    s.recovers(answered=1); out.append(s)

    s = Story.found('recover-expired', before, [FIRST, 'Tea first'], [T, T + 400000], calls=(A, B))
    s.step(T + RECOVER_FOR, {'recover': True}, phase='recovering', do=[read(B)], wake=T + 400000 + RECOVER_FOR)
    s.step(T + 400000 + RECOVER_FOR, {'clock': True}, phase='recovered', marked=False, wake=None)
    s.recovers(); out.append(s)

    s = Story.found('recover-day-passed', before, [FIRST], [T + 5800])
    s.step(T + 46800000, {'recover': True}, phase='recovered', marked=False)
    s.recovers('dropped'); out.append(s)

    s = Story.found('recover-no-session', before, [], [], source='typed')
    s.step(R, {'recover': True}, phase='recovered', marked=False)
    s.recovers('dropped'); out.append(s)

    s = Story.found('recover-result-empty', before, [FIRST], [T + 5800])
    s.step(R, {'recover': True}, phase='recovering', do=[read(A)], wake=expiry)
    s.step(R + 200, result(A, message=last('went_away', '')), phase='recovered', marked=False, wake=None)
    s.recovers(answered=1); out.append(s)

    s = Story('recover-no-mark', before, calls=())
    s.step(R, {'recover': True}, phase='recovered')
    s.recovers('dropped'); out.append(s)

    late = T + 42900000
    s = Story.found('recover-result-after-midnight', before, [FIRST], [late])
    s.step(late + 180000, {'recover': True}, phase='recovering', do=[read(A)], wake=late + RECOVER_FOR)
    s.step(T + 43205000, result(A, message=last('went_away', water)), phase='recovered', marked=False, wake=None)
    s.recovers('dropped'); out.append(s)

    s = Story.found('press-during-recovery', before, [FIRST], [T + 5800])
    s.given['callIds'] = [B]
    s.step(R, {'recover': True}, phase='recovering', do=[read(A)], wake=expiry)
    s.step(R + 100, result(A, code='conflict'), wake=R + 100 + RESULT_POLL)
    s.begins((B,))
    s.step(R + 2000, {'press': True}, phase='connecting', do=[door(B)], heard=[R + 2000], wake=R + 2000 + OPEN_WAIT)
    s.recovers('press')
    s.step(R + 2400, heard(B, started(B)), phase='listening', do=[MIC_OPEN], wake=R + 2000 + TAKE_MAX)
    s.step(R + 5200, result(A, message=last('went_away', water)))
    out.append(s)

    s = Story.found('press-refused-with-mark-standing', before, [FIRST], [late])
    s.step(late + 180000, {'recover': True}, phase='recovering', do=[read(A)], wake=late + RECOVER_FOR)
    s.step(T + 43200000 - 10000, {'press': True})
    s.ends('dayEnd', heard=False)
    s.step(T + 43200000 - 5000, result(A, message=last('went_away', water)), phase='recovered', saved=[water], marked=False, wake=None)
    s.step(T + 43200000 - 4000, {'press': True})
    s.recovers(answered=1); out.append(s)

    s = Story.found('undo-after-press-over-recovery', before, [FIRST], [T + 5800])
    s.given['callIds'] = [B]
    s.step(R, {'recover': True}, phase='recovering', do=[read(A)], wake=expiry)
    s.step(R + 200, result(A, message=last('went_away', water)), phase='recovered', saved=[water], marked=False, wake=None)
    s.recovers(answered=1)
    s.begins((B,))
    s.step(R + 2000, {'press': True}, phase='connecting', do=[door(B)], heard=[R + 2000], marked=True, wake=R + 2000 + OPEN_WAIT)
    s.step(R + 2400, heard(B, started(B)), phase='listening', do=[MIC_OPEN], wake=R + 2000 + TAKE_MAX)
    s.step(R + 2500, {'frames': [[QUIET, 10], [SPEECH, 12], [QUIET, 7]]}, send=[audio(1, 29), COMMIT])
    s.step(R + 5900, heard(B, turn(1, 'Tea first.')), shown=[['Tea first.']], saved=['Tea first.'], heard=[R + 5900])
    s.step(R + 6000, {'end': True}, phase='ending', do=[MIC_CLOSED], send=[END], wake=R + 6000 + END_WAIT)
    s.step(R + 6700, heard(B, last('completed', 'Tea first.')), phase='ended', marked=False, wake=None)
    s.ends('person', turns=1, commits=1)
    s.step(R + 9000, {'undo': True}, shown=[[]], saved=[])
    out.append(s)

    typed = placed(before, [FIRST + ' Cold water']) + ' And home.'
    s = unsettled_end('undo-refused-during-recovery')
    s.step(T + 21100, {'recover': True}, phase='recovering', do=[read(A)], wake=expiry)
    s.step(T + 22000, {'changed': {'body': typed, 'source': 'spoken'}}, stored=typed)
    s.step(T + 23000, {'undo': True})
    s.step(T + 23500, result(A, message=last('went_away', water)), phase='recovered', marked=False, wake=None)
    s.recovers(answered=1); out.append(s)

    s = unsettled_end('undo-after-recovery')
    s.step(T + 21100, {'recover': True}, phase='recovering', do=[read(A)], wake=expiry)
    s.step(T + 21300, result(A, message=last('went_away', water)), phase='recovered', saved=[water], marked=False, wake=None)
    s.recovers(answered=1)
    s.step(T + 25000, {'undo': True}, saved=[], source='typed')
    out.append(s)

    s = unsettled_end('undo-after-recovery-and-room-returned')
    s.step(T + 21100, {'recover': True}, phase='recovering', do=[read(A)], wake=expiry)
    s.step(T + 21300, result(A, message=last('went_away', water)), phase='recovered', saved=[water], marked=False, wake=None)
    s.recovers(answered=1)
    s.step(T + 24000, {'recover': True})
    s.step(T + 25000, {'undo': True}, saved=[], source='typed')
    out.append(s)

    then = 'Tea first. Then out.'
    s = Story.found('recover-during-recovery', before, [FIRST, 'Tea first'], [T + 4450, T + 8200], calls=(A, B))
    s.step(R, {'recover': True}, phase='recovering', do=[read(A), read(B)], wake=T + 4450 + RECOVER_FOR)
    s.step(R + 200, result(B, message=last('went_away', then)), saved=[FIRST, then])
    s.step(R + 300, {'recover': True})
    s.step(R + 400, result(A, message=last('went_away', water)), phase='recovered', saved=[water, then], marked=False, wake=None)
    s.recovers(answered=2); out.append(s)

    s = Story.found('recover-at-a-due-poll', before, [FIRST], [T + 5800])
    s.step(R, {'recover': True}, phase='recovering', do=[read(A)], wake=expiry)
    s.step(R + 100, result(A, code='conflict'), wake=R + 100 + RESULT_POLL)
    s.step(R + 100 + RESULT_POLL, {'recover': True}, do=[read(A)], wake=expiry)
    s.step(R + 5300, result(A, message=last('went_away', water)), phase='recovered', saved=[water], marked=False, wake=None)
    s.recovers(answered=1); out.append(s)

    s = Story.found('undo-after-refused-press-with-mark-standing', before, [FIRST], [late])
    s.step(late + 180000, {'recover': True}, phase='recovering', do=[read(A)], wake=late + RECOVER_FOR)
    s.step(T + 43200000 - 10000, {'press': True})
    s.ends('dayEnd', heard=False)
    s.step(T + 43200000 - 9000, {'undo': True})
    s.step(T + 43200000 - 5000, result(A, message=last('went_away', water)), phase='recovered', saved=[water], marked=False, wake=None)
    s.recovers(answered=1); out.append(s)

    # An answer whose write did not commit is read again RESULT_POLL after the store's word, and its part is written then.
    s = Story.found('unsaved-recovery-write', before, [FIRST, 'Tea first'], [T + 4450, T + 8200], calls=(A, B))
    s.step(R, {'recover': True}, phase='recovering', do=[read(A), read(B)], wake=T + 4450 + RECOVER_FOR)
    s.step(R + 200, result(B, message=last('went_away', then)), saved=[FIRST, then])
    s.unsaved(R + 300, saved=[FIRST, 'Tea first'], wake=R + 300 + RESULT_POLL)
    s.step(R + 400, result(A, message=last('went_away', water)), saved=[water, 'Tea first'])
    s.step(R + 300 + RESULT_POLL, {'clock': True}, do=[read(B)], wake=T + 8200 + RECOVER_FOR)
    s.step(R + 5500, result(B, message=last('went_away', then)), phase='recovered', saved=[water, then], marked=False, wake=None)
    s.recovers(answered=2); out.append(s)

    # The last answer, its write not committed, is read again and written: the recovery that write had ended goes on reading.
    s = Story.found('unsaved-last-answer-is-read-again', before, [FIRST], [T + 5800])
    s.step(R, {'recover': True}, phase='recovering', do=[read(A)], wake=expiry)
    s.step(R + 200, result(A, message=last('went_away', water)), phase='recovered', saved=[water], marked=False, wake=None)
    s.unsaved(R + 300, phase='recovering', saved=[FIRST], marked=True, wake=R + 300 + RESULT_POLL)
    s.step(R + 300 + RESULT_POLL, {'clock': True}, do=[read(A)], wake=expiry)
    s.step(R + 5500, result(A, message=last('went_away', water)), phase='recovered', saved=[water], marked=False, wake=None)
    s.recovers(answered=1); out.append(s)

    # An Undo during a recovery, its write not committed: the recovery reads on, its answer writes, and Undo is offered again.
    s = unsettled_end('unsaved-undo-during-a-recovery')
    s.step(T + 21100, {'recover': True}, phase='recovering', do=[read(A)], wake=expiry)
    s.step(T + 21200, {'undo': True}, phase='recovered', saved=[], source='typed', marked=False, wake=None)
    s.unsaved(T + 21300, phase='recovering', saved=[FIRST + ' Cold water'], source='spoken', marked=True, wake=expiry)
    s.step(T + 21500, result(A, message=last('went_away', water)), phase='recovered', saved=[water], marked=False, wake=None)
    s.recovers(answered=1)
    s.step(T + 21600, {'undo': True}, saved=[], source='typed')
    out.append(s)

    # A recovery's last write landed and the clear after it did not: the mark stands, and Undo guards on the page written.
    s = unsettled_end('unsaved-only-a-recoverys-write-landed')
    s.step(T + 21100, {'recover': True}, phase='recovering', do=[read(A)], wake=expiry)
    s.step(T + 21300, result(A, message=last('went_away', water)), phase='recovered', saved=[water], marked=False, wake=None)
    s.recovers(answered=1)
    s.unsaved(T + 21400, saved=[water], marked=True)
    s.step(T + 21500, {'undo': True}, saved=[], source='typed', marked=False)
    out.append(s)

    # A recovery begun in the step whose save then did not commit reads by no mark the store holds: with none stored it ends,
    # dropped, and with an older mark stored it starts again from that mark.
    older = mark_of(before, [], [T - 1000], calls=(C,))
    for name, stored in [('unsaved-recovery-begun-on-no-stored-mark', None), ('unsaved-recovery-begun-on-an-older-mark', older)]:
        s = pressed(name)
        if stored is not None:
            s.given['mark'] = copy.deepcopy(stored)
        s.mark = copy.deepcopy(stored)
        s.unsaved(T + 50)
        s.step(T + 400, heard(A, started(A)), phase='listening', do=[MIC_OPEN], wake=T + TAKE_MAX)
        s.step(T + 1000, heard(A, text(1, 'Walked')), shown=[[U('Walked')]])
        s.step(T + 1500, {'end': True}, phase='ending', do=[MIC_CLOSED], send=[END], wake=T + 1500 + END_WAIT)
        s.step(T + 1500 + END_WAIT, {'recover': True}, phase='recovering', do=[shut(A), read(A)], shown=[['Walked']], saved=['Walked'], source='spoken',
               heard=[T + 1000], marked=True, wake=T + 1000 + RECOVER_FOR)
        s.ends('person', heard=False, turns=1)
        s.mark = copy.deepcopy(stored)
        if stored is None:
            s.unsaved(T + 16550, phase='recovered', stored='Up early.\n', source='typed', wake=None)
            s.recovers('dropped')
            s.step(T + 16600, result(A, message=last('went_away', 'Walked to the river.')))
        else:
            s.unsaved(T + 16550, do=[read(C)], stored='Up early.\n', source='typed', wake=T - 1000 + RECOVER_FOR)
            s.step(T + 16600, result(A, message=last('went_away', 'Walked to the river.')))
            s.step(T + 16700, result(C, message=last('went_away', 'Tea first.')), phase='recovered', stored='Up early.\n\nTea first.', source='spoken',
                   marked=False, wake=None)
            s.recovers(answered=1)
        out.append(s)

    # A restart on an older take's mark writes that take's words, which move no Undo of this take's.
    s = pressed('unsaved-restart-on-an-older-mark-moves-no-undo')
    s.given['mark'] = copy.deepcopy(older)
    s.mark = copy.deepcopy(older)
    s.unsaved(T + 50)
    s.step(T + 400, heard(A, started(A)), phase='listening', do=[MIC_OPEN], wake=T + TAKE_MAX)
    s.step(T + 1000, heard(A, text(1, 'Walked')), shown=[[U('Walked')]])
    s.step(T + 1500, {'end': True}, phase='ending', do=[MIC_CLOSED], send=[END], wake=T + 1500 + END_WAIT)
    s.step(T + 16500, {'recover': True}, phase='recovering', do=[shut(A), read(A)], shown=[['Walked']], saved=['Walked'], source='spoken',
           heard=[T + 1000], marked=True, wake=T + 1000 + RECOVER_FOR)
    s.ends('person', heard=False, turns=1)
    s.mark = copy.deepcopy(older)
    s.unsaved(T + 16550, do=[read(C)], stored='Up early.\n', source='typed', wake=T - 1000 + RECOVER_FOR)
    s.step(T + 16700, result(C, message=last('went_away', 'Tea first.')), phase='recovered', stored='Up early.\n\nTea first.', source='spoken',
           marked=False, wake=None)
    s.recovers(answered=1)
    s.step(T + 16800, {'undo': True})
    out.append(s)

    # A recovery begun on the end wait's mark, which did not land, starts again on the turn's mark of the same session heard
    # earlier; the read already in flight is not ordered again, and its second answer is no answer.
    s = opening('unsaved-restart-on-the-same-session-heard-earlier')
    s.step(T + 1000, heard(A, turn(1, 'Walked.')), shown=[['Walked.']], saved=['Walked.'], source='spoken', heard=[T + 1000])
    s.step(T + 1500, heard(A, text(2, 'Cold')), shown=[['Walked.', U('Cold')]])
    s.step(T + 1600, {'end': True}, phase='ending', do=[MIC_CLOSED], send=[END], wake=T + 1600 + END_WAIT)
    landed_page, landed_mark = s.stored, copy.deepcopy(s.mark)
    s.step(T + 16600, {'recover': True}, phase='recovering', do=[shut(A), read(A)], shown=[['Walked. Cold']], saved=['Walked. Cold'],
           heard=[T + 1500], wake=T + 1500 + RECOVER_FOR)
    s.ends('person', heard=False, turns=2)
    s.stored, s.mark = landed_page, landed_mark
    s.unsaved(T + 16650, wake=T + 1000 + RECOVER_FOR)
    s.step(T + 16700, result(A, message=last('went_away', 'Walked. Cold water.')), phase='recovered', saved=['Walked. Cold water.'], marked=False,
           wake=None)
    s.recovers(answered=1)
    s.step(T + 16800, result(A, message=last('went_away', 'Walked. Cold water.')))
    s.step(T + 16900, {'undo': True}, saved=[], source='typed')
    out.append(s)

    # A turn settles after words of the next were heard, and nothing is heard after it: the end wait's mark, which did not land,
    # differs from the turn's in its words alone. The recovery reads on by the stored one, whose page the answer finds.
    s = opening('unsaved-recovery-begun-on-a-mark-of-more-words')
    s.step(T + 900, heard(A, text(2, 'Cold')), shown=[[U('Cold')]])
    s.step(T + 1000, heard(A, turn(1, 'Walked.')), shown=[['Walked.', U('Cold')]], saved=['Walked.'], source='spoken', heard=[T + 1000])
    s.step(T + 1600, {'end': True}, phase='ending', do=[MIC_CLOSED], send=[END], wake=T + 1600 + END_WAIT)
    landed_page, landed_mark = s.stored, copy.deepcopy(s.mark)
    s.step(T + 16600, {'recover': True}, phase='recovering', do=[shut(A), read(A)], shown=[['Walked. Cold']], saved=['Walked. Cold'], heard=[T + 1000],
           wake=T + 1000 + RECOVER_FOR)
    s.ends('person', heard=False, turns=2)
    s.stored, s.mark = landed_page, landed_mark
    s.unsaved(T + 16650)
    s.step(T + 16700, result(A, message=last('went_away', 'Walked. Cold water.')), phase='recovered', saved=['Walked. Cold water.'], marked=False,
           wake=None)
    s.recovers(answered=1); out.append(s)

    # A recovery reads its day by the phone's offset at each step: a zone into the next day drops the mark.
    s = Story.found('recover-zone-leaves-the-marks-day', before, [FIRST], [T + 5800])
    s.step(R, {'recover': True}, phase='recovering', do=[read(A)], wake=expiry)
    s.step(R + 1000, {'zone': 46800}, phase='recovered', marked=False, wake=None)
    s.recovers('dropped'); out.append(s)

    # A mark whose lengths stop short of the page: its last part is whitespace, and text follows it.
    s = Story.found('recover-mark-that-stops-short', before, ['Walked.', ' '], [T + 5800, T + 5800], calls=(A, B), stored='Up early.\n\nWalked.  Tea')
    s.mark['pageDigest'] = digest(s.stored)
    s.given['mark'] = copy.deepcopy(s.mark)
    s.step(R, {'recover': True}, phase='recovered', marked=False)
    s.recovers('dropped'); out.append(s)

    # A mark whose lengths cover the page, but whose parts a newline parts where a take writes a space.
    s = Story.found('recover-mark-whose-space-is-a-newline', before, ['Walked.', 'Tea'], [T + 5800, T + 5800], calls=(A, B), stored='Up early.\n\nWalked.\nTea')
    s.mark['pageDigest'] = digest(s.stored)
    s.given['mark'] = copy.deepcopy(s.mark)
    s.step(R, {'recover': True}, phase='recovered', marked=False)
    s.recovers('dropped'); out.append(s)

    # A mark with no part saved, whose page holds words after the head all the same.
    s = Story.found('recover-mark-of-no-words-under-a-page-with-some', before, [''], [T + 5800], stored='Up early.\n\nTea', source='typed')
    s.mark['pageDigest'] = digest(s.stored)
    s.given['mark'] = copy.deepcopy(s.mark)
    s.step(R, {'recover': True}, phase='recovered', marked=False)
    s.recovers('dropped'); out.append(s)

    # A page that another hand gives the mark's digest while its sessions are read, and the mark's lengths leave a word of it out:
    # the first answer finds that, writes nothing and drops the mark, and the other session is asked for no more.
    fuller = 'Up early.\n\nWalked. Tea'
    s = Story.found('recover-mark-found-not-to-fit-at-an-answer', before, ['Walked.', ''], [T + 5800, T + 5900], calls=(A, B))
    s.mark['pageDigest'] = digest(fuller)
    s.given['mark'] = copy.deepcopy(s.mark)
    s.step(R, {'recover': True}, phase='recovering', do=[read(A), read(B)], wake=expiry)
    s.step(R + 100, {'changed': {'body': fuller, 'source': 'spoken'}}, stored=fuller)
    s.step(R + 200, result(A, message=last('went_away', 'Walked on.')), phase='recovered', marked=False, wake=None)
    s.recovers('dropped', answered=1); out.append(s)

    # Marks no take writes: a part one byte short of its last character, and a part longer than the page holds.
    for name, parts, cut in [('recover-mark-cuts-a-character', ['Caf\u00e9', 'Tea'], -1), ('recover-mark-past-the-page', [FIRST], 5)]:
        s = Story.found(name, before, parts, [T + 5800] * len(parts), calls=(A, B)[:len(parts)])
        s.mark['sessions'][0]['bytesSaved'] += cut
        s.given['mark'] = copy.deepcopy(s.mark)
        s.step(R, {'recover': True}, phase='recovered', marked=False)
        s.recovers('dropped'); out.append(s)
    return out


def story_text(story):
    line = lambda value: json.dumps(value, ensure_ascii=False)
    lines = ['{', f'  "format": {line(story["format"])},', f'  "name": {line(story["name"])},', f'  "given": {line(story["given"])},', '  "steps": [']
    for index, step in enumerate(story['steps']):
        out = step['out']
        lines += [f'    {{"at": {step["at"]}, "in": {line(step["in"])},',
                  f'     "out": {{"phase": {line(out["phase"])}, "do": {line(out["do"])}, "send": {line(out["send"])},',
                  f'             "page": {line(out["page"])},',
                  f'             "saved": {line(out["saved"])},',
                  f'             "mark": {line(out["mark"])},',
                  f'             "wakeAt": {line(out["wakeAt"])}}}}}' + (',' if index + 1 < len(story['steps']) else '')]
    lines += ['  ],', f'  "end": {line(story["end"])},', f'  "recovered": {line(story["recovered"])}', '}']
    written = '\n'.join(lines) + '\n'
    if json.loads(written) != story: raise ValueError(story['name'] + ': the story does not read back as written')
    return written


def documents():
    stories = [story.document() for story in open_stories() + quick_stories() + word_stories() + end_stories() + bridge_stories() + recovery_stories()]
    if len({story['name'] for story in stories}) != len(stories): raise ValueError('story names repeat')
    return {'pauses.json': vectors(pause_cases()), 'saves.json': vectors(save_scenes()),
            **{'takes/' + story['name'] + '.json': story_text(story) for story in stories}}


if __name__ == '__main__':
    parser = argparse.ArgumentParser()
    parser.add_argument('--check', action='store_true')
    args = parser.parse_args()
    written = documents()
    on_disk = {str(path.relative_to(ROOT)) for path in ROOT.rglob('*.json')}
    if args.check:
        if set(written) != on_disk: raise ValueError('story file set differs: ' + ', '.join(sorted(set(written) ^ on_disk)))
        for name, document in written.items():
            if (ROOT / name).read_text() != document: raise ValueError(name + ': stale story')
        print(f'{len(written)} Talk story files match their declarations')
    else:
        for name in on_disk - set(written): (ROOT / name).unlink()
        for name, document in written.items(): (ROOT / name).write_text(document)
