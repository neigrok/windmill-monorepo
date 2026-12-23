// One Coach conversation as every frame draws it (boards 07.1, 07.3, 07.5, 08.1, 08.4 and 10.1; the states they do not
// draw from the iPhone's 11.2 to 11.21): the log, each answer with its receipts, its end and the line of what Coach read,
// the notice of what stands between the person and a question, and the composer.

import React, { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { ArrowUp, BookOpen, Check, ImageOff, Plus, RotateCcw, Square, X } from 'lucide-react';
import { useFollowEnd } from '../../../platform/agent/followEnd.js';
import { pictureSource } from '../../../platform/agent/pictures.js';
import { useAskSignal } from '../../../platform/ai-services/react.js';
import { Id } from '../../../platform/domain-kit/entities.js';
import { FORMAT_LOCALE } from '../../../platform/i18n/index.js';
import { track } from '../../../telemetry/beacon.js';
import { CoachThread } from '../domain/conversation.js';
import { t } from '../i18n/index.js';
import { MarkdownBlock, useMarkdownBlocks } from '../markdown/Markdown.jsx';
import { detectPlatform } from '../shortcuts/shortcutMap.js';
import { StepFacts } from '../step/StepFacts.js';
import { readLine } from './WhatCoachRead.jsx';
import { receiptLine } from './receiptLine.js';
import { PictureRefused, prepareCoachPicture } from './roadmapCoach.js';
import './proposal/proposal.css';

const DAY = new Intl.DateTimeFormat(FORMAT_LOCALE, { day: 'numeric', month: 'long' });
const TIME = new Intl.DateTimeFormat(FORMAT_LOCALE, { hour: 'numeric', minute: '2-digit' });
const CONNECT_HREF = '/app/connect?product=roadmap';

// A running turn's step line (Roadmap · iOS 11.2): what Coach is doing, by the ability it runs now, in fixed words, a
// reader's naming the roadmap as not theirs. A turn reading the roadmap, or between calls, says so in the conversation's
// own.
const STEP_LINES = {
  get_nodes: () => t('roadmap.coach.line.steps'),
  find_nodes: (reader) => (reader ? t('roadmap.coach.line.searchingReader') : t('roadmap.coach.line.searching')),
  get_progress: () => t('roadmap.coach.line.progress'),
  get_diagnostics: (reader) => (reader ? t('roadmap.coach.line.checkingReader') : t('roadmap.coach.line.checking')),
  list_trees: () => t('roadmap.coach.readingAll'),
  set_progress: () => t('roadmap.coach.line.marking'),
  update_node: () => t('roadmap.coach.line.changing'),
  create_node: () => t('roadmap.coach.line.adding'),
  connect: () => t('roadmap.coach.line.linking'),
  propose_roadmap_change: () => t('roadmap.coach.line.proposing'),
};

const END_WORDS = {
  declined: () => t('roadmap.coach.end.declined'),
  failed: () => t('roadmap.coach.end.failed'),
  stopped: () => t('roadmap.coach.end.stopped'),
  interrupted: () => t('roadmap.coach.end.interrupted'),
};

// `shown` is the conversation as the device draws it, `{ conversation, writing, pictures }`, or null in a fresh chat;
// `about` what it is about, `{ treeId, stepId }`; `proposals` the slot a message's proposals stand in after its answer,
// which names each one's roadmap with `titleOf`.
export function Conversation({ coach, snapshot, shown, about, title, titleOf, proposals, onRead }) {
  const { turns, chat, tree } = coach;
  const scroller = useRef(null);
  const messages = shown?.conversation.messages ?? [];
  const here = about.treeId === coach.treeId;
  const reader = here && !coach.owner;
  const stepOfChat = here && about.stepId !== null && tree.nodesById.has(about.stepId) ? about.stepId : null;
  // The room this conversation's roadmap stands in: a conversation about another roadmap reads, and asks nothing here.
  const elsewhere = about.treeId !== null && !here;
  const running = chat.thread !== null && snapshot.turn?.thread.record === chat.thread;
  const [picture, setPicture] = useState(null);
  const [photoFault, setPhotoFault] = useState(null);
  const askSignal = useAskSignal();

  // A turn taken back before it began gives the field its picture again, with its question.
  const withdrawn = snapshot.withdrawn;
  useEffect(() => { if (withdrawn?.picture) setPicture(withdrawn.picture); }, [withdrawn]);

  // The answer streaming in, as it is drawn: its words change at every delta the stream brings, which can come faster than
  // the screen draws, so they are taken, and read as Markdown, at most once a frame. The newest words stay in sight of a reader at the end.
  const live = useOncePerFrame(snapshot.live);
  const last = messages.at(-1);
  useFollowEnd(() => scroller.current, { conversation: chat.thread, asked: messages.findLast((message) => !message.isCoach)?.id.record },
    [messages.length, last?.text, last?.state, live?.text, snapshot.refusal, snapshot.fault, snapshot.writes, photoFault]);

  const ask = async (question, sent = picture) => {
    if ((question === '' && !sent) || elsewhere) return;
    setPicture(null);
    setPhotoFault(null);
    const turn = await turns.send({ question, picture: sent, signal: askSignal(),
      ...(chat.thread === null ? { about: { treeId: coach.treeId, stepId: stepOfChat } } : { thread: new Id(chat.thread, CoachThread) }) });
    if (turn === null) setPicture(sent);
    else if (chat.thread === null) coach.show(turn.thread.record);
    return turn;
  };

  const step = {
    canOpen: (id) => here && tree.nodesById.has(id),
    open: coach.openStep,
  };

  return (
    <>
      <div ref={scroller} className="st-coach-scroll">
        <ol className="st-coach-log" role="log" aria-live="polite" aria-busy={running}>
          {messages.length === 0 && !elsewhere && <Greeting coach={coach} title={title} stepId={stepOfChat} reader={reader} all={about.treeId === null} />}
          {messages.map((message) => (message.isCoach
            ? <CoachMessage key={message.id.record} message={message} snapshot={snapshot} live={live} shown={shown} coach={coach} title={title} titleOf={titleOf}
              owner={here && coach.owner} step={step} proposals={proposals} onRead={onRead} />
            : <PersonMessage key={message.id.record} message={message} pictures={shown.pictures} />))}
        </ol>
        {messages.length === 0 && !elsewhere && (
          <div className="st-coach-suggestions">
            {(stepOfChat === null ? [t('roadmap.coach.ask.next'), t('roadmap.coach.ask.realistic'), t('roadmap.coach.ask.missing')]
              : reader ? [t('roadmap.coach.ask.stepStart'), t('roadmap.coach.ask.stepUnlocks')]
                : [t('roadmap.coach.ask.stepStart'), t('roadmap.coach.ask.stepSplit'), t('roadmap.coach.ask.stepUnlocks')]
            ).map((question) => <button key={question} type="button" className="st-coach-suggestion" onClick={() => ask(question, null)}>{question}</button>)}
          </div>
        )}
        <div className="st-coach-notices" role="status">
          <Notice snapshot={snapshot} elsewhere={elsewhere} photoFault={photoFault} signedIn={snapshot.seat !== null && turns.seat.kind === 'bound'}
            onRetry={() => ask(snapshot.draft.trim())} onSignIn={coach.signIn} />
        </div>
      </div>
      <Composer coach={coach} snapshot={snapshot} picture={picture} running={running} closed={elsewhere}
        placeholder={running ? (snapshot.stopping ? t('roadmap.coach.stopping') : STEP_LINES[snapshot.calling]?.(reader)
          ?? (about.treeId === null ? t('roadmap.coach.readingAll') : reader ? t('roadmap.coach.readingReader') : t('roadmap.coach.reading')))
          : stepOfChat !== null ? t('roadmap.coach.placeholderStep') : reader ? t('roadmap.coach.placeholderReader') : t('roadmap.coach.placeholder')}
        onAsk={ask} onPicture={setPicture} onPhotoFault={setPhotoFault} />
    </>
  );
}

// A fresh chat (07.3, 08.4): Coach says what it knows, of the roadmap or of the step the conversation is about.
function Greeting({ coach, title, stepId, reader, all }) {
  if (all) return null;
  if (stepId === null) {
    return <li className="st-coach-message"><p className="st-coach-bubble st-coach-bubble--coach">
      {reader ? t('roadmap.coach.greetingReader', { roadmap: title }) : t('roadmap.coach.greeting', { roadmap: title })}
    </p></li>;
  }
  const facts = new StepFacts(coach.tree, coach.progress, stepId);
  const label = facts.step.label.trim() || t('roadmap.step.untitled');
  const waits = facts.column === 'upNext' && facts.unlocks.length === 1 ? facts.unlocks[0].step.label.trim() : '';
  const words = {
    done: () => t('roadmap.coach.greetingStepDone', { step: <strong>{label}</strong> }),
    locked: () => t('roadmap.coach.greetingStepLocked', { step: <strong>{label}</strong> }),
    upNext: () => (waits ? t('roadmap.coach.greetingStepWaited', { step: <strong>{label}</strong>, next: <strong>{waits}</strong> })
      : t('roadmap.coach.greetingStepNext', { step: <strong>{label}</strong> })),
  }[facts.column]();
  return <li className="st-coach-message"><p className="st-coach-bubble st-coach-bubble--coach st-coach-bubble--names">{words}</p></li>;
}

function PersonMessage({ message, pictures }) {
  return (
    <li className="st-coach-message st-coach-message--person">
      {message.pictures.map((picture) => {
        const row = pictures.get(picture.id);
        return row
          ? <img key={picture.id} className="st-coach-picture" src={pictureSource({ mediaType: row.mediaType, data: row.original })} width={row.width} height={row.height}
            alt={t('roadmap.coach.photo.sent')} />
          : <span key={picture.id} className="st-coach-picture st-coach-picture--elsewhere" role="img" aria-label={t('roadmap.coach.photo.elsewhere')}><ImageOff size={20} aria-hidden /></span>;
      })}
      {message.text && <p className="st-coach-bubble st-coach-bubble--person">{message.text}</p>}
    </li>
  );
}

// Coach's answer: its words as they arrive, each block of them a bubble (board 07.1) and a rule a hairline between them, the
// receipt of each direct write, how its turn ended where it did not complete, the line of what Coach read, and the proposals
// it made, in their slot.
function CoachMessage({ message, snapshot, live, shown, coach, title, titleOf, owner, step, proposals, onRead }) {
  const mine = snapshot.turn?.coach.equals(message.id) === true;
  const blocks = useMarkdownBlocks(live?.message.equals(message.id) ? live.text : message.text);
  const running = message.state === 'running';
  // While its turn runs a message records no receipt yet: the page that runs it holds each write as it lands.
  const receipts = message.receipts ?? snapshot.writes.filter((write) => write.message.equals(message.id)).map((write) => write.facts.json);
  const fateOf = (index) => shown.conversation.fates.find((fate) => fate.messageId.equals(message.id) && fate.receipt === index)?.fate ?? null;
  const end = message.state === 'completed' ? (message.truncated ? t('roadmap.coach.end.cutShort') : null) : END_WORDS[message.state]?.() ?? null;
  const read = readLine(message.calls, { title, owner, photo: questionHoldsPicture(shown.conversation, message) });
  return (
    <li className="st-coach-message st-coach-message--coach">
      {blocks.map((block, index) => (
        <MarkdownBlock key={index} block={block} step={step} className={block.type === 'rule' ? 'st-coach-rule' : 'st-coach-bubble st-coach-bubble--coach'} />
      ))}
      {receipts.map((receipt, index) => {
        const undone = fateOf(index) === 'undone';
        return (
          <p key={index} className="st-coach-line st-coach-receipt">
            {undone ? <RotateCcw size={12} strokeWidth={2} aria-hidden /> : <Check size={12} strokeWidth={2} aria-hidden />}
            {receiptLine(receipt, undone ? 'undone' : null)}
          </p>
        );
      })}
      {end && <p className="st-coach-line">{end}</p>}
      {running && !mine && !shown.writing.has(message.id.record) && <p className="st-coach-line">{t('roadmap.coach.answeringElsewhere')}</p>}
      {read && (
        <button type="button" className="st-coach-line st-coach-read" onClick={() => onRead(message.id.record)}>
          <BookOpen size={12} strokeWidth={2} aria-hidden />{read}
        </button>
      )}
      {proposals({ proposals: shown.conversation.proposals.filter((each) => each.proposal.messageId.equals(message.id)), titleOf })}
    </li>
  );
}

// A value as it stood at the last frame drawn: a change schedules one frame, which takes whatever the value is by then.
function useOncePerFrame(value) {
  const [drawn, setDrawn] = useState(value);
  const latest = useRef(value);
  const frame = useRef(0);
  useEffect(() => {
    latest.current = value;
    if (frame.current !== 0) return;
    frame.current = requestAnimationFrame(() => {
      frame.current = 0;
      setDrawn(latest.current);
    });
  }, [value]);
  useEffect(() => () => cancelAnimationFrame(frame.current), []);
  return drawn;
}

// Whether the question an answer answers carried a picture: the person's message said before it.
function questionHoldsPicture(conversation, answer) {
  const at = conversation.messages.indexOf(answer);
  const question = conversation.messages.slice(0, at).findLast((message) => !message.isCoach);
  return (question?.pictures.length ?? 0) > 0;
}

// What stands between the person and a question (Coach engine §7), said once above the field in gym Coach's words. The
// field stays open under it: the next question is what asks again, and what heals a refusal that stood. It stands in a
// status that is empty until there is something to say, so what appears there is announced.
function Notice({ snapshot, elsewhere, photoFault, signedIn, onRetry, onSignIn }) {
  const { refusal, fault } = snapshot;
  const said = (words, act = null, detail = null) => (
    <div className="st-coach-notice">
      <p>{words}</p>
      {detail && <p>{detail}</p>}
      {act}
    </div>
  );
  const button = (label, run) => <button type="button" className="st-coach-button" onClick={run}>{label}</button>;
  const again = button(t('roadmap.common.tryAgain'), onRetry);
  const useAgain = (at) => (at ? t('roadmap.coach.access.useAgain', { day: DAY.format(at), time: TIME.format(at) }) : null);
  if (elsewhere) return said(t('roadmap.coach.fault.noRoom'));
  if (photoFault) return said(photoFault === 'unsupported' ? t('roadmap.coach.fault.photo') : t('roadmap.coach.fault.photoUnloaded'));
  if (fault) {
    return said({ 'no-room': () => t('roadmap.coach.fault.noRoom'), gone: () => t('roadmap.coach.fault.gone'), unsaved: () => t('roadmap.coach.fault.unsaved'),
      'no-answer': () => t('roadmap.coach.access.noAnswer') }[fault]());
  }
  if (!refusal) return null;
  switch (refusal.state) {
    case 'offline': return said(t('roadmap.coach.access.offline'), again);
    case 'busy': return said(t('roadmap.coach.access.busy'));
    case 'too-long': return said(t('roadmap.coach.access.tooLong'));
    case 'allowance': return signedIn ? said(t('roadmap.coach.access.allowance'), null, useAgain(refusal.resetsAt))
      : said(t('roadmap.coach.access.allowanceSignIn'), button(t('roadmap.coach.access.signInVerb'), onSignIn));
    case 'capacity': return said(
      refusal.period === 'day' ? t('roadmap.coach.access.day') : refusal.resetsAt ? t('roadmap.coach.access.monthBack', { day: DAY.format(refusal.resetsAt) }) : t('roadmap.coach.access.month'),
      <a className="st-coach-button" href={CONNECT_HREF}>{t('roadmap.coach.access.ownAgent')}</a>,
      refusal.period === 'day' ? useAgain(refusal.resetsAt) : null);
    case 'sign-in': return said(t('roadmap.coach.access.signIn'), button(t('roadmap.coach.access.signInVerb'), onSignIn));
    case 'update': return said(t('roadmap.coach.access.update'), button(t('roadmap.coach.access.updateVerb'), () => window.location.reload()));
    case 'off': return said(t('roadmap.coach.access.off'));
    default: return said(t('roadmap.coach.access.noAnswer'), again);
  }
}

// The field (07.1, 08.1): attach one picture, ask with Enter and break a line with Shift-Enter, Stop in Send's place
// while this conversation's turn runs here, with the turn's step line in the field's. The Enter that commits an input
// method's composition asks nothing. The draft is the page's Coach's.
function Composer({ coach, snapshot, picture, running, closed, placeholder, onAsk, onPicture, onPhotoFault }) {
  const { turns, frame } = coach;
  const field = useRef(null);
  const picker = useRef(null);
  const [preparing, setPreparing] = useState(false);
  const draft = snapshot.draft;

  // Each door of the room that opens Coach returns to the field.
  useEffect(() => { field.current?.focus({ preventScroll: true }); }, [coach.asked]);
  useLayoutEffect(() => {
    field.current.style.height = 'auto';
    field.current.style.height = `${field.current.scrollHeight}px`;
  }, [draft, placeholder]);

  // A question refused or put off stays in the field, which takes the focus back from Send or the ask's dialog.
  const askHere = async (question) => {
    if (snapshot.askingFirst) return;
    if (await onAsk(question) === null) field.current?.focus({ preventScroll: true });
  };

  const attach = async (event) => {
    const file = event.target.files?.[0];
    event.target.value = '';
    if (!file) return;
    setPreparing(true);
    try {
      onPicture(await prepareCoachPicture(file));
      onPhotoFault(null);
      track('roadmap_coach_picture_added', { source: 'file' });
    } catch (error) {
      const reason = error instanceof PictureRefused ? 'unsupported' : 'unloaded';
      onPhotoFault(reason);
      track('roadmap_coach_picture_failed', { source: 'file', reason });
    } finally {
      setPreparing(false);
    }
  };

  return (
    <form className="st-coach-composer" onSubmit={(event) => { event.preventDefault(); askHere(draft.trim()); }}>
      <div className={`st-coach-field${closed ? ' is-closed' : ''}`}>
        {picture && (
          <div className="st-coach-draft-picture">
            <img src={pictureSource(picture.original)} alt={t('roadmap.coach.photo.ready')} />
            <button type="button" aria-label={t('roadmap.coach.photo.remove')} onClick={() => {
              onPicture(null);
              track('roadmap_coach_picture_removed');
            }}><X size={12} strokeWidth={2.5} aria-hidden /></button>
          </div>
        )}
        <input ref={picker} className="st-coach-file" type="file" accept="image/*" hidden onChange={attach} />
        <button type="button" className="st-coach-attach" aria-label={t('roadmap.coach.photo.add')} disabled={closed || running || preparing || picture !== null}
          onClick={() => picker.current.click()}><Plus size={16} strokeWidth={2} aria-hidden /></button>
        <textarea ref={field} className="st-coach-input" rows={1} value={running ? '' : draft} placeholder={placeholder} aria-label={placeholder}
          readOnly={running} disabled={closed}
          onChange={(event) => turns.setDraft(event.target.value)}
          onKeyDown={(event) => {
            if (event.key !== 'Enter' || event.shiftKey || event.nativeEvent.isComposing || event.keyCode === 229) return;
            event.preventDefault();
            if (!running) askHere(draft.trim());
          }} />
        {running
          ? <button type="button" className="st-coach-send" aria-label={t('roadmap.coach.stop')} disabled={snapshot.stopping} onClick={() => turns.stop()}>
            <Square size={12} fill="currentColor" aria-hidden /></button>
          : <button type="submit" className="st-coach-send" aria-label={t('roadmap.coach.send')} aria-busy={snapshot.askingFirst || undefined}
            disabled={closed || preparing || snapshot.askingFirst || (draft.trim() === '' && picture === null)}>
            <ArrowUp size={16} strokeWidth={2} aria-hidden /></button>}
      </div>
      {frame !== 'page' && <p className="st-coach-hint">{t('roadmap.coach.hint', { chord: detectPlatform() === 'windows' ? 'Ctrl-K' : '⌘K' })}</p>}
    </form>
  );
}
