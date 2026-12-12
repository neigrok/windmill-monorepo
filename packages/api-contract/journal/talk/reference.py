#!/usr/bin/env python3
# A reference of Journal Talk's pure parts, from docs/foundation/journal-talk.md §5 and this folder's README.
# check.py requires it to give every output a story states by hand. It reads no expectation and writes no file.
import copy
import datetime
import hashlib

TAKE_MAX, OPEN_WAIT, BRIDGE_WAIT, BRIDGE_RETRY, END_WAIT, RESULT_POLL, RECOVER_FOR = 600000, 15000, 10000, 2000, 15000, 5000, 600000
FRAME, SAMPLES, PAUSE, MIN_TURN, SPEECH_MIN, MAX_BRIDGES, PAGE_MAX, DAY = 100, 2400, 7, 10, 10737, 3, 131072, 86400000
# How long before the phone's midnight a take's day ends, so that a save ordered at its last deadline commits inside the day.
DAY_MARGIN = 5000
# ECMAScript's WhiteSpace and LineTerminator, as the journal corpus trims: U+0085 is content.
WHITESPACE = '\t\n\v\f\r                  　﻿'
# Deadlines of one instant take effect in this order: those that end a take or a session's reading, then the others.
DEADLINES = ['dayEnd', 'limit', 'openWait', 'bridgeWait', 'endWait', 'expiry', 'retry', 'poll']
ORDERS = ['microphone', 'close', 'open', 'read']
ENDS = {'end': 'person', 'background': 'background', 'microphoneTaken': 'microphone', 'captureFailed': 'capture'}


def utf8(text):
    return len(text.encode())


def utf16(text):
    return len(text.encode('utf-16-le')) // 2


def digest(text):
    return hashlib.sha256(text.encode()).hexdigest()[:16]


def holds_text(text):
    return text.strip(WHITESPACE) != ''


def joined(texts):
    return ' '.join(text for text in texts if holds_text(text))


def expand(items):
    return [value for item in items for value in ([item[0]] * item[1] if isinstance(item, list) else [item])]


def local_day(at, offset):
    return (datetime.date(1970, 1, 1) + datetime.timedelta(days=(at + offset * 1000) // DAY)).isoformat()


# D-5: a page read by a mark's lengths, as its head and each session's part; None when the mark does not fit the page. A
# mark fits only the page its head, the blank line and its parts one space apart give back byte for byte, or, while no
# part has bytes, its head and whitespace alone.
def located(text, mark):
    page, before = text.encode(), mark['bytesBefore']
    lengths = [session['bytesSaved'] for session in mark['sessions']]
    cursor, pieces = before + (2 if before and any(lengths) else 0), []
    for length in lengths:
        cursor += 1 if length and any(pieces) else 0
        pieces.append(page[cursor:cursor + length])
        cursor += length
    if before > len(page) or cursor > len(page):
        return None
    try:
        head, parts, tail = page[:before].decode(), [piece.decode() for piece in pieces], page[before:].decode()
    except UnicodeDecodeError:
        return None
    if any(lengths):
        rebuilt = page[:before] + (b'\n\n' if before else b'') + b' '.join(piece for piece in pieces if piece)
        return (head, parts) if rebuilt == page else None
    return (head, parts) if not holds_text(tail) else None


def energy(samples):
    return sum(sample * sample for sample in samples) // SAMPLES


# §5.2, one session's counters.
class PauseRule:
    def __init__(self):
        self.blocks, self.block, self.speech, self.quiet = [], [], 0, 0

    # Takes one frame into the blocks, and answers whether it is speech.
    def speaks(self, level):
        floor = min(self.blocks[-10:], default=0)
        self.block.append(level)
        if len(self.block) == 10:
            self.blocks.append(sum(self.block) // 10)
            self.block = []
        return level >= 10 * floor and level >= SPEECH_MIN

    def commits_after(self, level):
        if self.speaks(level):
            self.speech, self.quiet = self.speech + 1, 0
        else:
            self.quiet += 1
        if self.quiet < PAUSE or self.speech < MIN_TURN:
            return False
        self.speech = self.quiet = 0
        return True


def commits(energies):
    rule = PauseRule()
    return [number for number, level in enumerate(energies, 1) if rule.commits_after(level)]


# §5.1: whether audio a quick open kept holds a speech frame, judged as a session's first frames would be.
def holds_speech(energies):
    rule = PauseRule()
    return any(rule.speaks(level) for level in energies)


# The day's page and the mark as the device holds them, written as SaveSpoken writes them. A page that holds no text
# is read as no page: its text is empty.
class Store:
    def __init__(self, page, mark):
        self.page, self.mark = page, mark
        # The page's text and the mark as each save of the step leaves them, which the store's word on that step is matched against.
        self.leaves = []

    def found(self):
        return self.page if self.page and holds_text(self.page['body']) else None

    def text(self):
        page = self.found()
        return page['body'] if page else ''

    def save(self, body, source, mark, while_page=None):
        if while_page is not None and digest(self.text()) != while_page:
            return False
        if body is not None:
            self.page = {'body': body, 'source': source} if holds_text(body) else None
        self.mark = mark
        self.leaves.append((self.text(), copy.deepcopy(mark)))
        return True


# §5.5 step 5: the sessions whose results are still to come, and when each is read again.
class Reading:
    def __init__(self):
        self.calls, self.polls, self.gone = [], {}, set()

    def stop(self, call):
        self.calls.remove(call)
        self.polls.pop(call, None)

    def answer(self, at, call, answer):
        if 'message' in answer:
            self.stop(call)
            return 'text'
        again = answer.get('unread') or answer['code'] == 'conflict' or (answer['code'] == 'result_gone' and call not in self.gone)
        if not again:
            self.stop(call)
            return 'kept'
        if answer.get('code') == 'result_gone':
            self.gone.add(call)
        self.polls[call] = at + RESULT_POLL
        return 'again'


# What one step orders and sends, whichever part does it: a take a press replaces keeps what it did in that step.
class Out:
    def __init__(self):
        self.do, self.send = [], []
        # What a save changed in what a part believes, beside the save's place among the step's saves.
        self.taken = []


# D9: a step's orders by kind, each once; an order to open a callId and one to close it cancel.
def listed(orders):
    opened = {order['open'] for order in orders if 'open' in order}
    closed = {order['close'] for order in orders if 'close' in order}
    kept = []
    for order in orders:
        (kind, value), = order.items()
        if (kind in ('open', 'close') and value in opened & closed) or order in kept:
            continue
        kept.append(order)
    return sorted(kept, key=lambda order: ORDERS.index(next(iter(order))))


class Session:
    def __init__(self, call, at):
        self.call, self.heard, self.door, self.started, self.last, self.lost = call, at, True, False, None, False
        self.turns, self.rule, self.commits, self.saved, self.answered, self.arrived = {}, PauseRule(), 0, '', False, False
        # The turns, and the last text, whose words the store holds.
        self.stored, self.last_stored = set(), False

    def words(self):
        if self.last is not None:
            return [(self.last, False)] if holds_text(self.last) else []
        return [(turn['text'], not turn['settled'] and not self.arrived) for _, turn in sorted(self.turns.items()) if holds_text(turn['text'])]

    # Words are shown settled only while the store holds them.
    def shown(self):
        if self.last is not None:
            return [(self.last, not self.last_stored)] if holds_text(self.last) else []
        return [(turn['text'], not self.arrived and not (turn['settled'] and number in self.stored))
                for number, turn in sorted(self.turns.items()) if holds_text(turn['text'])]

    def part(self):
        return joined(text for text, unsettled in self.words() if not unsettled)


class Take:
    def __init__(self, store, offset, calls, out):
        self.store, self.offset, self.calls, self.out = store, offset, calls, out
        self.phase, self.sessions, self.reading = None, [], Reading()
        self.frames, self.kept, self.microphone, self.end_owed, self.quick = 0, [], False, False, False
        self.cause, self.code, self.bridges, self.full, self.wrote = None, None, 0, False, False
        # Whether a save of its own has written the page; until one has, the store's word gives it its head again.
        self.page_saved = False
        self.bridge_ends = self.retry_at = self.end_sent = self.refusal = self.offer = None

    def press(self, at):
        self.pressed, self.day, self.day_number = at, local_day(at, self.offset), (at + self.offset * 1000) // DAY
        refused = self.refusal_at(at)
        if refused:
            return self.stop(refused)
        self.open_session(at)
        self.store.save(None, None, self.mark())
        self.phase = 'connecting'

    # D-7, R-22: a quick open's microphone opens at the press, before the room's save, the pull and §4's reads, and the
    # take keeps what it captures; the day's end and a page with no room refuse it before the microphone opens.
    def listen(self, at):
        self.pressed, self.day, self.day_number = at, local_day(at, self.offset), (at + self.offset * 1000) // DAY
        refused = self.refusal_at(at)
        if refused:
            return self.stop(refused)
        self.quick, self.microphone, self.phase = True, True, 'connecting'
        self.out.do.append({'microphone': 'open'})

    # §4's check of a quick open. Passed, the take reads its head only now, as a slow press does, writes the mark and
    # opens its door; refused, or with its day's end near or no room on the page, it drops what it kept.
    def checked(self, at, passed):
        refused = self.refusal_at(at) if passed else 'refused'
        if refused:
            return self.drop(refused)
        self.open_session(at)
        self.store.save(None, None, self.mark())

    # The page read as the take's head, and the press's own refusals: within END_WAIT of its day's end, or no room for
    # the blank line and one byte.
    def refusal_at(self, at):
        self.given, self.before, self.view = self.store.found(), self.store.text(), self.store.found()
        self.head, self.written = self.before.rstrip(WHITESPACE), self.before
        if at >= self.day_ends - END_WAIT:
            return 'dayEnd'
        if self.head and utf8(self.head) + 3 > PAGE_MAX:
            return 'pageFull'
        return None

    # A quick open that §4's check has not answered.
    def awaits_check(self):
        return self.quick and not self.sessions and self.phase != 'ended'

    # Whether the take's first session has said `started`.
    def opened(self):
        return bool(self.sessions) and self.sessions[0].started

    # A take that ends before its first `started` recorded nothing that reaches the page: the microphone closes, what a
    # quick open kept is dropped unsent, an opening door closes and the mark it wrote is cleared.
    def drop(self, cause, code=None):
        if self.microphone:
            self.out.do.append({'microphone': 'closed'})
        if self.sessions:
            if self.current.door:
                self.out.do.append({'close': self.current.call})
                self.current.door = False
            self.store.save(None, None, None)
        # An end the person owed after the speech kept is lost with it: the drop speaks for the take.
        if self.end_owed:
            self.cause = None
        self.microphone, self.kept, self.end_owed = False, [], False
        self.stop(cause, code)

    # Its day's end: the phone's midnight that ends the day of its press, by the offset of the step it is in, less DAY_MARGIN.
    @property
    def day_ends(self):
        return (self.day_number + 1) * DAY - self.offset * 1000 - DAY_MARGIN

    # A step outside its day writes no page: a take running or ending ends there, `dayEnd`; the microphone closes, `end` goes
    # where the session has started, the door closes, nothing is waited for, it shows the page as stored, and its mark clears.
    def leave_day(self):
        if self.phase in (None, 'ended'):
            return
        if not self.sessions:
            return self.drop('dayEnd')
        self.because('dayEnd')
        if self.microphone:
            self.out.do.append({'microphone': 'closed'})
        if self.phase == 'listening':
            self.out.send.append({'type': 'end'})
        if self.sessions and self.current.door:
            self.out.do.append({'close': self.current.call})
            self.current.door = False
        for session in self.sessions:
            session.arrived = True
        self.phase, self.microphone, self.kept, self.end_owed, self.reading = 'ended', False, [], False, Reading()
        self.bridge_ends = self.retry_at = self.end_sent = None
        self.store.save(None, None, None)
        self.view = self.store.found()

    def because(self, cause, code=None):
        self.cause = self.cause or cause
        self.code = code or self.code

    def stop(self, cause, code=None):
        self.because(cause, code)
        self.phase = 'ended'

    def open_session(self, at):
        self.current = Session(self.calls.pop(0), at)
        self.sessions.append(self.current)
        self.out.do.append({'open': self.current.call})

    def mark(self):
        return {'day': self.day, 'bytesBefore': utf8(self.head), 'pageDigest': digest(self.written),
                'sessions': [{'callId': session.call, 'bytesSaved': utf8(session.saved), 'heardAt': session.heard} for session in self.sessions]}

    def parts(self):
        return [session.saved if self.full and session.last is None else session.part() for session in self.sessions]

    # The page a save would write now: the passage after the page's text, the page as it was once a passage that was
    # saved holds no text, and nothing while no passage has been saved.
    def page(self):
        passage = joined(self.parts())
        if passage:
            return (self.head + '\n\n' if self.head else '') + passage, 'spoken'
        if self.wrote:
            return self.before, self.given['source'] if self.given else 'typed'
        return None, None

    def save(self, clear=False):
        body, source = self.page()
        if body is not None and utf8(body) > PAGE_MAX:
            return False
        # What this save replaces, which the store's word that it did not land gives back.
        stash = (self.written, self.wrote, self.page_saved, [(session.saved, set(session.stored), session.last_stored) for session in self.sessions])
        self.out.taken.append((len(self.store.leaves), 'take', (self, stash)))
        for session, part in zip(self.sessions, self.parts()):
            session.saved = part
            session.stored = {number for number, turn in session.turns.items() if turn['settled']}
            session.last_stored = session.last is not None
        if body is not None:
            self.written, self.wrote, self.page_saved = body, bool(joined(self.parts())), True
        self.store.save(body, source, None if clear else self.mark())
        if body is not None:
            self.view = self.store.page
        return True

    # The store says a save of the step before did not land: the take believes again what the store held before its first
    # save that did not, shows the page as stored once that is what it shows, and an ended take offers its Undo of that page.
    def unsaved(self, stash):
        if stash is not None:
            self.written, self.wrote, self.page_saved, states = stash
            for session, (saved, stored, last_stored) in zip(self.sessions, states):
                session.saved, session.stored, session.last_stored = saved, stored, last_stored
        # A take that has saved no page of its own reads its head again from the page the store holds, as at its press.
        if not self.page_saved:
            self.given, self.before = self.store.found(), self.store.text()
            self.head, self.written = self.before.rstrip(WHITESPACE), self.before
        if stash is not None and self.phase == 'ended':
            self.offer = self.offered()
        self.view = self.store.found()

    # Its Undo: the page it found, the page as it or its own recovery last saved it, and the sessions that are its own.
    def offered(self):
        return {'day': self.day, 'page': self.given, 'guard': self.written, 'calls': [session.call for session in self.sessions]}

    def place(self, session, text):
        session.last, session.answered, session.last_stored = text, True, False
        body, _ = self.page()
        if body is not None and utf8(body) > PAGE_MAX:
            session.last, session.last_stored = session.saved, True

    def finish(self):
        if self.microphone:
            self.out.do.append({'microphone': 'closed'})
        for session in self.sessions:
            session.arrived = True
        self.phase, self.microphone, self.kept, self.end_owed, self.reading = 'ended', False, [], False, Reading()
        self.bridge_ends = self.retry_at = self.end_sent = None
        unanswered = any(not session.answered for session in self.sessions)
        if not self.save(clear=not unanswered):
            self.store.save(None, None, self.mark() if unanswered else None)
        self.offer = self.offered()

    def end(self, at, cause):
        if cause == 'background' and self.bridge_ends is not None:
            return self.leave_bridge()
        if cause == 'background' and self.quick and self.phase != 'ended' and not self.opened():
            return self.drop(cause)
        if self.phase in ('ending', 'ended'):
            return
        if self.phase == 'connecting':
            # A quick open's kept audio that holds speech is sent at `started`, then `end`, as a bridge's is.
            if not self.quick or not holds_speech([level for _, level in self.kept]):
                return self.drop(cause)
            self.because(cause)
            self.out.do.append({'microphone': 'closed'})
            self.phase, self.microphone, self.end_owed = 'ending', False, True
            return
        self.because(cause)
        self.out.do.append({'microphone': 'closed'})
        self.phase, self.microphone = 'ending', False
        if self.bridge_ends is None:
            return self.send_end(at)
        self.end_owed = True

    # INV-3: a bridge does not go on in the background. Its kept frames are dropped and its opening is closed.
    def leave_bridge(self):
        session = self.current
        if session.door:
            self.out.do.append({'close': session.call})
        session.lost, session.door = True, False
        self.because('background')
        self.finish()

    def send_end(self, at):
        self.out.send.append({'type': 'end'})
        self.end_sent, self.end_owed = at, False

    def frame(self, level):
        if not self.microphone:
            return
        self.frames += 1
        if self.phase == 'listening':
            return self.send_audio(self.frames, level)
        self.kept.append((self.frames, level))

    def send_audio(self, number, level):
        send = self.out.send
        if send and send[-1].get('audio', [0, 0])[1] == number - 1:
            send[-1]['audio'][1] = number
        else:
            send.append({'audio': [number, number]})
        if self.current.rule.commits_after(level):
            send.append({'type': 'commit'})
            self.current.commits += 1

    def hears(self, call):
        if self.phase == 'ended' or not self.sessions:
            return False
        session = self.current
        return call == session.call and session.last is None and not session.lost

    def heard(self, at, call, message):
        if not self.hears(call):
            return
        session = self.current
        session.heard = at
        if message['type'] == 'started':
            return self.started(at, session)
        if message['type'] in ('text', 'turn'):
            return self.words(at, session, message)
        if not session.started:
            return self.refused(at, session, message['code'])
        self.place(session, message['text'])
        if message['code'] == 'provider_failed' and self.phase == 'listening':
            return self.bridge(at, written=True)
        self.because('service', message['code'])
        self.finish()

    def started(self, at, session):
        if session.started:
            return self.defect(session)
        session.started = True
        self.bridge_ends = self.retry_at = self.refusal = None
        if len(self.sessions) == 1 and not self.quick:
            self.out.do.append({'microphone': 'open'})
            self.phase, self.microphone = 'listening', True
            return
        for number, level in self.kept:
            self.send_audio(number, level)
        self.kept = []
        if self.end_owed:
            return self.send_end(at)
        self.phase = 'listening'

    def words(self, at, session, message):
        turn = session.turns.setdefault(message['turn'], {'text': '', 'settled': False})
        if message['type'] == 'text':
            turn['text'] += '' if turn['settled'] else message['delta']
            return
        turn['text'], turn['settled'] = message['text'], True
        if self.full or self.save():
            return
        self.full = True
        self.end(at, 'pageFull')

    def refused(self, at, session, code):
        session.door = False
        if code != 'concurrency_exhausted' or len(self.sessions) == 1:
            return self.give_up(session, code)
        self.refusal = code
        self.retry_at = at + BRIDGE_RETRY

    def give_up(self, session, code):
        if len(self.sessions) == 1:
            return self.drop('refused', code)
        session.answered = True
        self.because('bridge', code)
        self.finish()

    def unopened(self, call, code):
        if self.phase == 'ended' or not self.sessions or call != self.current.call or self.current.started:
            return
        session = self.current
        session.door = False
        self.give_up(session, code)

    def defect(self, session):
        self.out.do.append({'close': session.call})
        session.door = False
        if not self.opened():
            return self.drop('defect')
        session.lost = True
        self.because('defect')
        self.finish()

    def unreadable(self, call):
        if self.hears(call):
            self.defect(self.current)

    def lost(self, at, call):
        if not self.hears(call):
            return
        session = self.current
        session.lost, session.door = True, False
        if not self.opened():
            return self.drop('refused')
        if self.end_sent is not None:
            return self.finish()
        self.bridge(at, written=False)

    def bridge(self, at, written):
        lost = self.current
        if self.bridges == MAX_BRIDGES:
            self.because('bridge')
            return self.finish()
        self.bridges += 1
        self.open_session(at)
        if lost.lost:
            self.reading.calls.append(lost.call)
            self.out.do.append({'read': lost.call})
        if self.bridge_ends is None:
            self.bridge_ends = at + BRIDGE_WAIT
        self.retry_at = self.refusal = None
        self.phase = 'bridging' if self.phase == 'listening' else self.phase
        if not written or not self.save():
            self.store.save(None, None, self.mark())

    def result(self, at, answer):
        call = answer['callId']
        if self.phase == 'ended' or call not in self.reading.calls:
            return None
        outcome = self.reading.answer(at, call, answer)
        if outcome == 'again':
            return None
        session = next(session for session in self.sessions if session.call == call)
        session.answered = session.arrived = True
        if outcome == 'text':
            self.place(session, answer['message']['text'])
        self.save()
        return None

    def deadlines(self):
        if self.phase in (None, 'ended'):
            return []
        waits = [(at, 'poll', call) for call, at in self.reading.polls.items()]
        if self.phase != 'ending':
            waits += [(self.day_ends - END_WAIT, 'dayEnd', None), (self.pressed + TAKE_MAX, 'limit', None)]
        if not self.opened():
            # A quick open keeps BRIDGE_WAIT of audio at most, as far as the service reads ahead of `started`.
            waits.append((self.pressed + (BRIDGE_WAIT if self.quick else OPEN_WAIT), 'openWait', None))
        if self.bridge_ends is not None:
            waits.append((self.bridge_ends, 'bridgeWait', None))
        if self.retry_at is not None:
            waits.append((self.retry_at, 'retry', None))
        if self.end_sent is not None:
            waits.append((min(self.end_sent + END_WAIT, self.day_ends), 'endWait', None))
        return waits

    def fire(self, at, kind, call):
        if kind in ('dayEnd', 'limit'):
            return self.end(at, kind)
        if kind == 'openWait':
            return self.drop('refused')
        session = self.current
        if kind == 'poll':
            del self.reading.polls[call]
            return self.out.do.append({'read': call})
        if kind == 'retry':
            self.retry_at = self.refusal = None
            session.door = True
            return self.out.do.append({'open': session.call})
        if session.door:
            self.out.do.append({'close': session.call})
        if kind == 'bridgeWait':
            session.answered = True
            self.because('bridge', self.refusal)
        else:
            session.lost = True
        self.finish()

    def shows(self):
        # A quick open that has not read its head shows the page as stored.
        if self.quick and not self.sessions:
            return {'text': self.store.text(), 'unsettled': []}
        if self.phase == 'ended' or self.full:
            return {'text': self.view['body'] if self.view else '', 'unsettled': []}
        words = [word for session in self.sessions for word in session.shown()]
        if not words:
            return {'text': self.before, 'unsettled': []}
        text, ranges = self.head + '\n\n' if self.head else '', []
        for index, (word, unsettled) in enumerate(words):
            text += ' ' if index else ''
            ranges += [[utf16(text), utf16(text + word)]] if unsettled else []
            text += word
        return {'text': text, 'unsettled': ranges}

    def ends(self):
        if self.phase != 'ended':
            return None
        last = self.sessions[-1] if self.sessions else None
        return {'cause': self.cause, 'code': self.code, 'heard': bool(last and last.started and last.answered and not last.lost),
                'turns': sum(holds_text(turn['text']) for session in self.sessions for turn in session.turns.values()),
                'commits': sum(session.commits for session in self.sessions), 'bridges': self.bridges}


class Recovery:
    def __init__(self, store, offset, at, out, flying=()):
        self.store, self.offset, self.reading, self.out = store, offset, Reading(), out
        self.answered, self.outcome, self.phase, self.sessions = 0, None, 'recovering', []
        mark = store.mark
        if mark is None or mark['day'] != local_day(at, offset) or not mark['sessions']:
            return self.drop()
        # The sessions it reads, each with the instant it was last heard; the store's mark is its own while it names them.
        self.day, self.sessions = mark['day'], [(session['callId'], session['heardAt']) for session in mark['sessions']]
        # D13: a mark that does not fit the page that has its digest is no take's: it is dropped and nothing is written.
        if digest(store.text()) == mark['pageDigest'] and located(store.text(), mark) is None:
            return self.drop()
        for session in mark['sessions']:
            if at < session['heardAt'] + RECOVER_FOR:
                self.reading.calls.append(session['callId'])
                if session['callId'] not in flying:
                    self.out.do.append({'read': session['callId']})
        self.settle()

    def drop(self):
        self.store.save(None, None, None)
        self.end('dropped')

    def end(self, cause):
        self.phase, self.reading, self.outcome = 'recovered', Reading(), {'cause': cause, 'answered': self.answered}

    def settle(self):
        if self.phase == 'recovering' and not self.reading.calls:
            self.store.save(None, None, None)
            self.end('recovered')

    def check_day(self, at):
        if self.phase == 'recovering' and self.day != local_day(at, self.offset):
            self.drop()

    def names(self, mark):
        return mark is not None and [(session['callId'], session['heardAt']) for session in mark['sessions']] == self.sessions

    def state(self):
        return copy.deepcopy((self.phase, self.reading, self.answered, self.outcome))

    def restore(self, state):
        self.phase, self.reading, self.answered, self.outcome = copy.deepcopy(state)

    def read_again(self, call, at):
        self.reading.polls[call] = at

    def deadlines(self):
        if self.phase != 'recovering':
            return []
        heard = dict(self.sessions)
        return [(at, 'poll', call) for call, at in self.reading.polls.items()] + [(heard[call] + RECOVER_FOR, 'expiry', call) for call in self.reading.calls]

    def fire(self, at, kind, call):
        if kind == 'poll':
            del self.reading.polls[call]
            return self.out.do.append({'read': call})
        self.reading.stop(call)
        self.settle()

    # Answers the page it wrote, or None.
    def result(self, at, answer):
        call = answer['callId']
        if self.phase != 'recovering' or call not in self.reading.calls:
            return None
        outcome = self.reading.answer(at, call, answer)
        written = None
        if outcome == 'text':
            self.answered += 1
            written = self.replace(call, answer['message']['text'])
        self.settle()
        return written

    # D-5: a page that has the mark's digest is read by the mark's lengths, and the answered session's part replaced, under
    # the digest; the mark's clearing that may follow is a write of its own.
    def replace(self, call, text):
        mark, page = self.store.mark, self.store.text()
        if digest(page) != mark['pageDigest']:
            return None
        read = located(page, mark)
        if read is None:
            return self.drop()
        head, parts = read
        parts[[session['callId'] for session in mark['sessions']].index(call)] = text if holds_text(text) else ''
        passage = joined(parts)
        body = (head + '\n\n' if head else '') + passage
        if not passage or utf8(body) > PAGE_MAX:
            return None
        sessions = [dict(session, bytesSaved=utf8(part)) for session, part in zip(mark['sessions'], parts)]
        if not self.store.save(body, 'spoken', dict(mark, pageDigest=digest(body), sessions=sessions), while_page=mark['pageDigest']):
            return None
        return body

    def shows(self):
        return {'text': self.store.text(), 'unsettled': []}


# The device around the pure parts: it holds the store and the Undo an ended take offers, hands each input
# to the take or the recovery, and lets the deadlines due at an input's instant take effect before the input.
class Driver:
    def __init__(self, given):
        self.store, self.offset, self.calls = Store(given['page'], given['mark']), given['offsetSeconds'], list(given['callIds'])
        self.take = self.recovery = self.acting = self.shown = self.offer = None
        # The step before's saves: what each left in the store, and what each changed in what a part believes.
        self.ledger = ([], [])
        self.now = Out()

    def step(self, at, given):
        (name, value), = given.items()
        self.now = Out()
        for part in (self.take, self.recovery):
            if part is not None:
                part.out = self.now
        if name == 'changed':
            self.store.page = value
            return self.out(name)
        # Every step reads the phone's offset: the given one until a `zone` input says it is another.
        if name == 'zone':
            self.offset = value
        for part in (self.take, self.recovery):
            if part is not None:
                part.offset = self.offset
        self.store.leaves = []
        # The store's word on the saves of the step before is read before the deadlines of this one.
        if name == 'unsaved':
            self.store.page, self.store.mark = value['page'], value['mark']
            self.take_back(at)
        self.keep_to_day(at)
        self.advance(at)
        frames = expand(value) if name == 'frames' else [None]
        for index, level in enumerate(frames):
            if index:
                self.advance(at + FRAME * index)
            self.hand(at + FRAME * index, name, level if name == 'frames' else value)
            self.collect()
        self.ledger = (self.store.leaves, self.now.taken)
        return self.out(name)

    # Every part's deadlines take effect: a quick open keeps while a recovery still reads, until its press ends that.
    def advance(self, at):
        if self.recovery is not None:
            self.recovery.check_day(at)
        marked = [session['callId'] for session in (self.store.mark or {'sessions': []})['sessions']]
        while True:
            due = [(instant, DEADLINES.index(kind), marked.index(call) if call in marked else 0, index, kind, call)
                   for index, part in enumerate(self.parts()) for instant, kind, call in part.deadlines() if instant <= at]
            if not due:
                break
            instant, _, _, index, kind, call = min(due)
            self.parts()[index].fire(instant, kind, call)
        self.collect()

    def parts(self):
        return [part for part in (self.take, self.recovery) if part is not None]

    # A save of the step before did not land: those that landed are every save up to the last that leaves the store as it is
    # held, what the others changed is taken back, the latest first, and then a recovery reads by the stored mark.
    def take_back(self, at):
        leaves, taken = self.ledger
        held = (self.store.text(), self.store.mark)
        landed = max((index + 1 for index, leave in enumerate(leaves) if leave == held), default=0)
        stash, returned = None, False
        for index, kind, payload in reversed(taken):
            if index < landed:
                continue
            if kind == 'take':
                stash = payload
            elif kind == 'undo':
                offer, state = payload
                self.offer, returned = copy.deepcopy(offer), True
                if state is not None:
                    self.recovery.restore(state)
            else:
                call, state, guard = payload
                self.recovery.restore(state)
                self.recovery.read_again(call, at + RESULT_POLL)
                if guard is not None and self.offer is not None:
                    self.offer['guard'] = guard
        if self.take is not None:
            self.take.unsaved(stash[1] if stash is not None and stash[0] is self.take else None)
        self.collect()
        if returned and self.offer is not None and digest(self.store.text()) != digest(self.offer['guard']):
            self.offer = None
        recovery = self.recovery
        if recovery is not None and recovery.phase == 'recovering' and not recovery.names(self.store.mark):
            flying = {call for call in recovery.reading.calls if call not in recovery.reading.polls}
            self.recovery = Recovery(self.store, self.offset, at, self.now, flying)
            self.acting = self.recovery if self.acting is recovery else self.acting

    # A step outside the take's day writes no page: a take running or ending ends there, and its Undo is offered no more.
    def keep_to_day(self, at):
        today = local_day(at, self.offset)
        if self.offer is not None and self.offer['day'] != today:
            self.offer = None
        if self.take is not None and self.take.day != today:
            self.take.leave_day()

    # An ended take hands its Undo to the driver, and a take that ended having opened no session leaves a recovery that
    # still reads acting.
    def collect(self):
        if self.take is not None and self.take.offer is not None:
            self.offer, self.take.offer = self.take.offer, None
        take, recovery = self.take, self.recovery
        if take is not None and take.phase == 'ended' and not take.sessions and recovery is not None and recovery.phase == 'recovering':
            self.acting = recovery

    def hand(self, at, name, value):
        take, recovery = self.take, self.recovery
        running = take is not None and take.phase != 'ended'
        if name in ('press', 'listen'):
            if running:
                return
            pressed = self.take = Take(self.store, self.offset, self.calls, self.now)
            pressed.press(at) if name == 'press' else pressed.listen(at)
            # A press that opens no take changes nothing else: the Undo offered stays, and a recovery stays acting.
            if pressed.phase == 'ended':
                if self.acting is None or self.acting is not recovery:
                    self.acting = pressed
                return
            self.acting = pressed
            self.opened()
        elif name == 'checked':
            if running and take.awaits_check():
                take.checked(at, value)
                self.opened()
        elif name == 'recover':
            if running or (recovery is not None and recovery.phase == 'recovering'):
                return
            if self.store.mark is None and self.acting is not None:
                return
            self.recovery = self.acting = Recovery(self.store, self.offset, at, self.now)
        elif name == 'undo':
            self.undo()
        elif name == 'result':
            recovery = self.recovery if self.recovery is not None and self.recovery.phase == 'recovering' else None
            part = recovery or take
            if part is None:
                return
            before = (len(self.store.leaves), recovery.state(), (self.offer or {}).get('guard')) if recovery is not None else None
            written = part.result(at, value)
            # A recovery moves an Undo's guard only when every session it reads is the take's own.
            if written is not None and self.offer is not None and all(call in self.offer['calls'] for call, _ in recovery.sessions):
                self.offer['guard'] = written
            if written is not None and recovery is not None:
                index, state, guard = before
                self.now.taken.append((index, 'answer', (value['callId'], state, guard)))
        elif take is None:
            return
        elif name == 'frames':
            take.frame(value)
        elif name in ENDS:
            take.end(at, ENDS[name])
        elif name == 'heard':
            take.heard(at, value['callId'], value['message'])
        elif name == 'lost':
            take.lost(at, value['callId'])
        elif name == 'unopened':
            take.unopened(value['callId'], value['code'])
        elif name == 'unreadable':
            take.unreadable(value['callId'])

    # §5.1 step 2: a take that opens its first session withdraws the Undo offered and ends a recovery under way. A quick
    # open does so only once its check has passed.
    def opened(self):
        if not self.take.sessions:
            return
        self.offer = None
        if self.recovery is not None and self.recovery.phase == 'recovering':
            self.recovery.end('press')

    # §5.4 step 4: offered while the page differs from the page the take found, and taken once; it writes only while the
    # page's text is as the take or the recovery after it last saved it, clears the mark and ends a recovery under way.
    def undo(self):
        offer = self.offer
        page = (offer or {}).get('page') or {'body': '', 'source': 'typed'}
        if offer is None or offer['guard'] == page['body']:
            return
        self.offer = None
        index, reading = len(self.store.leaves), self.recovery is not None and self.recovery.phase == 'recovering'
        state = self.recovery.state() if reading else None
        if not self.store.save(page['body'], page['source'], None, while_page=digest(offer['guard'])):
            return
        self.now.taken.append((index, 'undo', (copy.deepcopy(offer), state)))
        self.take.view = self.store.page
        if reading:
            self.recovery.end('undo')

    def out(self, name):
        part = self.acting
        if name != 'changed':
            self.shown = part.shows()
        return {'phase': part.phase, 'do': listed(self.now.do), 'send': self.now.send, 'page': self.shown, 'saved': self.store.page,
                'mark': self.store.mark, 'wakeAt': min((instant for each in self.parts() for instant, _, _ in each.deadlines()), default=None)}


def play(story):
    driver = Driver(story['given'])
    outs = [driver.step(step['at'], step['in']) for step in story['steps']]
    return outs, driver.take.ends() if driver.take is not None else None, driver.recovery.outcome if driver.recovery is not None else None, driver.calls
