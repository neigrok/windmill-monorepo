import React, { useContext, useEffect, useId, useLayoutEffect, useRef, useState } from 'react';
import { createPortal, flushSync } from 'react-dom';
import { AlertCircle, BookOpen, Check, ChevronRight, Folder, Pencil, Plus, X } from 'lucide-react';
import { Button } from '../../../design-system';
import { focusableElements } from '../../../design-system/feedback/dialogFocus.js';
import { track } from '../../../telemetry/beacon.js';
import { DISCARD_DRAFT, GUIDE, LABELS, guideCounter } from '../copy.js';
import { openFolder } from '../folders/folderVisit.js';
import { t } from '../i18n/index.js';
import { OpeningGlyph } from '../OpeningMarks.jsx';
import { reportRoadmapFailure } from '../reportFailure.js';
import { TreeDoor } from '../room/useTreeVisit.js';
import { coverBeneath, useComposerViewport, useCoveredLayer } from '../step/composerFocus.js';
import { GuideDraft, hasGuide, withLineFeeds } from './GuideDraft.js';
import { useArrivalFade } from './useGuide.js';
import './guide.css';

const COULD_NOT_SAVE = { fact: t('roadmap.guide.saveFailed'), wayOut: t('roadmap.guide.saveFailedWayOut'), act: 'retry', label: t('roadmap.common.tryAgain') };
const RECOVERY_LINES = {
  refused: { fact: t('roadmap.guide.saveRefused'), wayOut: t('roadmap.guide.saveRefusedWayOut'), act: 'copy', label: t('roadmap.guide.copyDraft') },
  'not-owner': { fact: t('roadmap.guide.saveNotOwner'), wayOut: t('roadmap.guide.saveRefusedWayOut'), act: 'copy', label: t('roadmap.guide.copyDraft'), tone: 'neutral' },
  'folder-gone': { fact: t('roadmap.folder.folderGone'), wayOut: t('roadmap.guide.saveRefusedWayOut'), act: 'copy', label: t('roadmap.guide.copyDraft') },
  device: COULD_NOT_SAVE,
  'copy-failed': { fact: t('roadmap.guide.copyFailed'), wayOut: t('roadmap.guide.copyFailedWayOut'), act: 'copy', label: t('roadmap.guide.copyDraft') },
  copied: { fact: t('roadmap.guide.draftCopied'), wayOut: t('roadmap.guide.draftCopiedNote'), act: 'done', label: t('roadmap.guide.done'), tone: 'copied' },
};

// What the guides from above need to be read while the guide is written: the stack's 4px edges round one name and one
// line of text, then this tree's name under it.
const LEAST_CONTEXT = 8 + 19 + 6 + 26 + 14 + 19;

// A textarea does not say where its caret is drawn, so a hidden copy of the text before the caret measures the foot of
// the caret's line, in the field's own box.
function caretFoot(box, offset = box.selectionEnd) {
  const copy = document.createElement('div');
  copy.className = box.className;
  copy.style.cssText = `position: absolute; visibility: hidden; box-sizing: border-box; width: ${box.clientWidth}px; height: auto; min-height: 0; max-height: none; border: 0; white-space: pre-wrap; animation: none;`;
  copy.textContent = `${box.value.slice(0, offset)}\u200b`;
  box.after(copy);
  const foot = copy.offsetHeight;
  copy.remove();
  return foot;
}

// Reading and writing hold the window: everything beneath is inert and a press outside asks to leave. A roadmap's guide, or
// a folder's, whose `scope` is `folder`: it is named as one, says who reads it, and its events carry the scope.
export function GuideNote({ guide, band }) {
  const phone = band === 'phone';
  const { owner, above, scope } = guide;
  const ofFolder = scope === 'folder';
  const opening = guide.opened.writing;
  const text = withLineFeeds(guide.text);
  const written = hasGuide(guide.text);
  const stacked = above.length > 0;
  const openTree = useContext(TreeDoor);
  const [draft, setDraft] = useState(() => (opening ? new GuideDraft(guide.text) : null));
  const [caret, setCaret] = useState(() => (opening ? { offset: opening.offset, scroll: 0 } : null));
  const [discarding, setDiscarding] = useState(false);
  const [saving, setSaving] = useState(false);
  // What the footer says instead of who reads the guide: null, or which recovery line stands and its count, so a line
  // said again is a new one to a screen reader.
  const [line, setLine] = useState(null);
  const [ringed, setRinged] = useState(false);
  const [entering, setEntering] = useState(true);
  const [crowded, setCrowded] = useState(false);
  const layer = useRef(null);
  const paper = useRef(null);
  const body = useRef(null);
  const stack = useRef(null);
  const prose = useRef(null);
  const add = useRef(null);
  const ownHead = useRef(null);
  const context = useRef(null);
  const field = useRef(null);
  // Where the stack stood when writing began, and how far this tree's text was scrolled as guides from above came to
  // stand over it: read while the note renders, before the text is seated under them.
  const resumeAt = useRef(null);
  const wasStacked = useRef(stacked);
  const scrolledAlone = useRef(0);
  if (stacked && !wasStacked.current) scrolledAlone.current = prose.current?.scrollTop ?? 0;
  const confirmation = useRef(null);
  const stop = useRef(null);
  const lastPress = useRef(guide.opened.keyboard ? 'key' : 'pointer');
  const enterDown = useRef(false);
  const settled = useRef(false);
  const copyAttempt = useRef(0);
  const held = useRef(null);
  const keys = useRef(null);
  const titleId = useId();
  const describerId = useId();
  const discardId = useId();
  const lossId = useId();
  const viewport = useComposerViewport(phone);
  const writing = draft !== null;
  const fullScreen = phone && (owner || writing);
  const savable = writing && draft.changed && draft.fits;
  const standing = line && RECOVERY_LINES[line.says];
  const copied = line?.says === 'copied';
  held.current = draft;
  useArrivalFade(prose, guide.arrival);

  // The note dissolves out before it closes; under reduced motion it closes at once.
  const close = () => {
    if (settled.current) return;
    settled.current = true;
    const frame = layer.current ?? paper.current;
    if (!frame || window.matchMedia('(prefers-reduced-motion: reduce)').matches) {
      guide.close();
      return;
    }
    frame.animate([{ opacity: 1 }, { opacity: 0 }], { duration: 160, easing: 'ease-out', fill: 'forwards' }).finished.then(guide.close);
  };

  // Leaving returns to reading, or to the entry for a draft begun from confirmed-empty Add guide.
  const leave = () => {
    copyAttempt.current += 1;
    setDiscarding(false);
    setLine(null);
    if (!writing || opening) {
      close();
      return;
    }
    setDraft(null);
  };
  // A save in flight holds the frame: nothing leaves until it settles.
  const requestLeave = () => {
    if (saving) return;
    if (draft?.changed) {
      setDiscarding(true);
      return;
    }
    if (draft) track('roadmap_guide', { step: 'cancel', scope });
    leave();
  };

  // How far this tree's text is scrolled, as a share of what is hidden of it: its own scroll with nothing above, and
  // under guides from above how far it has passed the top of the stack that scrolls.
  const proseScroll = () => {
    const own = prose.current;
    if (!own) return 0;
    if (!stacked) {
      const hidden = own.scrollHeight - own.clientHeight;
      return hidden > 0 ? own.scrollTop / hidden : 0;
    }
    const hidden = own.offsetHeight - stack.current.clientHeight;
    const passed = stack.current.getBoundingClientRect().top - own.getBoundingClientRect().top;
    return hidden > 0 ? Math.min(1, Math.max(0, passed / hidden)) : 0;
  };

  // Flushed, so the field takes focus inside the press that asked for it and a phone raises its keyboard. `landed`
  // says the press landed in the text: under guides from above its line is then brought into view, as the field
  // stands lower and shorter than the text did.
  const begin = (via, offset, landed = false) => {
    if (!owner) return;
    track('roadmap_guide', { step: 'edit', via, scope });
    resumeAt.current = stacked ? stack.current.scrollTop : null;
    const scroll = proseScroll();
    flushSync(() => {
      setCaret({ offset, scroll, shown: stacked && landed });
      setDraft(new GuideDraft(guide.text));
    });
  };

  // A save no door took leaves its reason standing as a line; one made while that line offers Try again is the retry.
  // The line moves no focus: it stands under the control the person used, the field after ⌘↩ or the footer's button.
  const save = async () => {
    if (!savable || saving || discarding) return;
    if (standing?.act === 'retry') track('roadmap_guide', { step: 'retry', reason: line.says, scope });
    setSaving(true);
    const reason = await guide.save(draft);
    setSaving(false);
    if (!reason) {
      leave();
      return;
    }
    setLine((before) => ({ says: reason, nth: (before?.nth ?? 0) + 1 }));
  };

  const copy = async () => {
    const attempt = ++copyAttempt.current;
    const refusal = line.refusal ?? line.says;
    let outcome = 'failed';
    try {
      if (typeof navigator.clipboard?.writeText === 'function') {
        await navigator.clipboard.writeText(draft.text);
        outcome = 'copied';
      }
    } catch (error) {
      if (error?.name !== 'NotAllowedError' && error?.name !== 'SecurityError') reportRoadmapFailure('roadmap-guide-copy', error);
    }
    track('roadmap_guide', { step: 'copy', outcome, scope });
    if (attempt !== copyAttempt.current) return;
    setLine((before) => before && { says: outcome === 'copied' ? 'copied' : 'copy-failed', refusal, nth: before.nth + 1 });
  };

  // A save in flight holds the draft it is sending, as it holds the frame.
  const loadLatest = () => {
    if (saving) return;
    copyAttempt.current += 1;
    track('roadmap_guide', { step: 'loadLatest', scope });
    setLine(null);
    setCaret({ offset: text.length, scroll: 0 });
    setDraft(new GuideDraft(guide.text));
  };

  // While the note holds the window its keys work wherever focus stands: Escape leaves, ⌘↩ saves, and Tab walks the
  // frame's own stops, which WebKit would otherwise leave for the page.
  keys.current = (event) => {
    if (event.defaultPrevented) return;
    if (event.key === 'Escape') {
      event.preventDefault();
      event.stopPropagation();
      if (discarding) setDiscarding(false);
      else requestLeave();
      return;
    }
    // ⌘↩ presses Save or Try again and no other act, and a held key is one press: its repeats neither save again nor
    // press the button focus stands on.
    if (event.key === 'Enter' && (event.metaKey || event.ctrlKey) && writing) {
      event.preventDefault();
      if (!event.repeat && (!standing || standing.act === 'retry')) save();
      return;
    }
    if (event.key === 'Enter' && event.repeat && event.target.closest?.('button')) {
      event.preventDefault();
      return;
    }
    if (event.key !== 'Tab') return;
    event.preventDefault();
    const frame = discarding ? confirmation.current : paper.current;
    const stops = focusableElements(frame);
    const at = stops.indexOf(document.activeElement);
    const next = at < 0 ? stops.at(event.shiftKey ? -1 : 0) : stops[(at + (event.shiftKey ? -1 : 1) + stops.length) % stops.length];
    (next ?? frame).focus();
  };
  useEffect(() => {
    const onKey = (event) => keys.current(event);
    document.addEventListener('keydown', onKey);
    return () => document.removeEventListener('keydown', onKey);
  }, []);

  // The prose wears its focus ring only when a key brought focus to it.
  useEffect(() => {
    const key = () => { lastPress.current = 'key'; };
    const pointer = () => { lastPress.current = 'pointer'; };
    document.addEventListener('keydown', key, true);
    document.addEventListener('pointerdown', pointer, true);
    return () => {
      document.removeEventListener('keydown', key, true);
      document.removeEventListener('pointerdown', pointer, true);
    };
  }, []);

  // The folder went while its guide was written: the line says so at once over a draft worth keeping, and goes where the
  // folder comes back.
  useEffect(() => {
    if (guide.gone && draft?.changed) setLine((before) => ({ says: 'folder-gone', nth: (before?.nth ?? 0) + 1 }));
    if (!guide.gone) setLine((before) => (before?.says === 'folder-gone' ? null : before));
  }, [guide.gone]);

  useLayoutEffect(() => coverBeneath(layer.current), []);
  useCoveredLayer(paper, discarding);

  // A note with no guide of its own and none above closes.
  useEffect(() => {
    if (!writing && !written && above.length === 0) guide.close();
  }, [writing, written, above]);

  // The field reserves the draft’s height; the phone page flexes it into the remaining body.
  useLayoutEffect(() => {
    const box = field.current;
    if (!box) return undefined;
    const fit = () => {
      box.style.height = 'auto';
      if (!phone) {
        const draftHeight = caretFoot(box, box.value.length) + box.offsetHeight - box.clientHeight;
        box.style.minHeight = '0px';
        box.style.height = `${Math.max(64, draftHeight + parseFloat(getComputedStyle(box).lineHeight))}px`;
        return;
      }
      box.style.minHeight = '';
      box.style.height = `${box.scrollHeight + box.offsetHeight - box.clientHeight}px`;
    };
    fit();
    const observer = phone ? null : new ResizeObserver(fit);
    observer?.observe(body.current);
    window.addEventListener('resize', fit);
    return () => {
      observer?.disconnect();
      window.removeEventListener('resize', fit);
    };
  }, [draft?.text, phone, guide.text, line]);

  // Writing starts where reading stood: the caret where the press landed, the field scrolled as far as the prose was.
  useLayoutEffect(() => {
    const box = field.current;
    if (!caret || !box) return;
    box.focus({ preventScroll: true });
    box.setSelectionRange(caret.offset, caret.offset);
    box.scrollTop = caret.scroll * (box.scrollHeight - box.clientHeight);
    if (!caret.shown) return;
    const edges = getComputedStyle(box);
    const foot = caretFoot(box);
    const head = foot - parseFloat(edges.paddingBottom) - parseFloat(edges.lineHeight) - parseFloat(edges.paddingTop);
    if (foot > box.scrollTop + box.clientHeight) box.scrollTop = foot - box.clientHeight;
    else if (head < box.scrollTop) box.scrollTop = head;
  }, [caret]);

  // Where the note's focus rests while it reads: this tree's text, or Add guide where it has none. Under guides from
  // above that start it below the fold, the stack takes the focus and its ring in its place: it scrolls from the
  // keyboard, Enter does nothing there, and Tab walks the names above and then the text.
  const rest = () => {
    const own = prose.current ?? add.current;
    if (!own) return paper.current?.querySelector('.st-guide-close');
    if (!stacked) return own;
    const firstLine = own.getBoundingClientRect().top + parseFloat(getComputedStyle(own).lineHeight);
    return firstLine <= stack.current.getBoundingClientRect().bottom ? own : stack.current;
  };

  // Leaving a draft returns the stack to where it was read, with this tree's guide in view: brought to the top where
  // it would stand outside.
  useLayoutEffect(() => {
    if (writing) return;
    if (stacked && resumeAt.current !== null) {
      const frame = stack.current;
      frame.scrollTop = resumeAt.current;
      const own = (prose.current ?? add.current).getBoundingClientRect();
      const line = parseFloat(getComputedStyle(prose.current ?? add.current).lineHeight);
      const shown = frame.getBoundingClientRect();
      if (own.top + line > shown.bottom || own.bottom - line < shown.top) {
        frame.scrollTop += (ownHead.current ?? prose.current ?? add.current).getBoundingClientRect().top - shown.top - parseFloat(getComputedStyle(frame).paddingTop);
      }
    }
    resumeAt.current = null;
    rest()?.focus({ preventScroll: true });
  }, [writing]);

  // Guides from above that answer while the note reads stand over this tree's text and move nothing: the text stays
  // mounted with its selection, and the stack scrolls on by what now stands above it. Where they go, the focus the
  // stack or own text held falls to the page, and the next reading control takes it.
  useLayoutEffect(() => {
    const own = prose.current;
    if (stacked && !wasStacked.current && !writing && own) {
      const frame = stack.current;
      const standsAt = own.getBoundingClientRect().top - frame.getBoundingClientRect().top - parseFloat(getComputedStyle(frame).paddingTop) + frame.scrollTop;
      frame.scrollTop = standsAt + scrolledAlone.current;
    }
    wasStacked.current = stacked;
    if (!writing && !discarding && document.activeElement === document.body) rest()?.focus({ preventScroll: true });
  }, [stacked, written]);

  // While the guide is written from 744px the guides from above take what the window leaves once the field has its
  // height. Where that cannot hold one name and one line of text they are not drawn.
  const contextual = writing && !phone && stacked;
  useLayoutEffect(() => {
    if (!contextual) return undefined;
    const fit = () => {
      const fieldHeight = Math.max(parseFloat(getComputedStyle(field.current).minHeight), caretFoot(field.current, field.current.value.length));
      const bodyStyle = getComputedStyle(body.current);
      const room = body.current.clientHeight - parseFloat(bodyStyle.paddingTop) - fieldHeight - parseFloat(bodyStyle.rowGap);
      setCrowded(room < LEAST_CONTEXT);
    };
    fit();
    const observer = new ResizeObserver(fit);
    for (const part of [body.current, field.current]) observer.observe(part);
    window.addEventListener('resize', fit);
    return () => {
      observer.disconnect();
      window.removeEventListener('resize', fit);
    };
  }, [contextual, draft?.text]);

  useLayoutEffect(() => {
    if (discarding) confirmation.current.focus({ preventScroll: true });
    else field.current?.focus({ preventScroll: true });
  }, [discarding]);

  // Crossing 744px swaps the footer's buttons for the other band's, which drops the focus one of them held to the page:
  // the stop in the same place takes it.
  useLayoutEffect(() => {
    if (document.activeElement !== document.body || !stop.current) return;
    const { group, index, element, role } = stop.current;
    const next = group ? paper.current.querySelectorAll(`${group} button`)[index]
      : element?.isConnected ? element
      : role === 'close' ? paper.current.querySelector('.st-guide-close, .st-guide-cancel')
      : role === 'edit' ? paper.current.querySelector('.st-guide-pencil, .st-guide-edit') : null;
    if (next?.isConnected) next.focus({ preventScroll: true });
  }, [phone]);

  // When the field gives up height, to a line that arrives beneath it or a keyboard that rises, the caret's line stays
  // in view.
  useLayoutEffect(() => {
    const box = field.current;
    if (!box) return undefined;
    let height = box.clientHeight;
    const observer = new ResizeObserver(() => {
      const shrank = box.clientHeight < height;
      height = box.clientHeight;
      if (!shrank || document.activeElement !== box) return;
      const foot = caretFoot(box);
      if (foot > box.scrollTop + box.clientHeight) box.scrollTop = foot - box.clientHeight;
    });
    observer.observe(box);
    return () => observer.disconnect();
  }, [writing]);

  // A room change discards a changed draft; closing restores the connected entry or roadmap title.
  useEffect(() => () => {
    copyAttempt.current += 1;
    if (!settled.current && held.current?.changed) track('roadmap_guide', { step: 'discard', scope });
    requestAnimationFrame(() => {
      if (document.activeElement !== document.body && document.activeElement?.isConnected && !document.activeElement.closest('[inert]')) return;
      const target = [
        guide.entry.current,
        document.querySelector('.st-roadmap-title'),
        document.querySelector('.st-roadmap-switcher button'),
        document.querySelector('.st-roadmap-identity'),
      ].find((element) => element?.isConnected && !element.closest('[inert]'));
      target?.focus({ preventScroll: true });
    });
  }, []);

  const title = writing
    ? (hasGuide(draft.base) ? t('roadmap.guide.edit') : GUIDE.add)
    : owner ? GUIDE.title : GUIDE.authorsNote;
  const audience = ofFolder ? (guide.deviceOnly ? t('roadmap.folder.guideDevice') : t('roadmap.folder.guideAudience'))
    : guide.deviceOnly ? t('roadmap.guide.deviceDisclosure')
    : phone ? t('roadmap.guide.disclosurePhone') : t('roadmap.guide.disclosure');
  const Subject = ofFolder ? Folder : BookOpen;
  const subject = ofFolder ? t('roadmap.folder.guideName', { folder: guide.roadmapTitle }) : guide.roadmapTitle;
  const paperClasses = ['st-guide-paper'];
  if (entering) paperClasses.push('is-entering');
  if (phone) paperClasses.push('st-guide-paper--phone');
  if (fullScreen) paperClasses.push('st-guide-paper--owner-phone');
  if (writing) paperClasses.push('st-guide-paper--writing');
  // The footer's last button: the standing line's act, else Save, which waits for a change that fits. Done keeps the
  // draft and returns to the refusal it was copied under; leaving it is Cancel's to ask.
  const acts = { retry: save, copy, done: () => setLine((before) => before && { says: before.refusal, nth: before.nth + 1 }) };
  const act = standing
    ? { label: standing.label, run: acts[standing.act], waits: false }
    : { label: t('roadmap.common.save'), run: save, waits: !savable };
  const elsewhere = writing && draft.outdatedBy(guide.text) && (
    <div className="st-guide-status" role="status">
      {phone ? <>
        <span><strong>{t('roadmap.guide.changedElsewherePhone')}</strong> <span>{t('roadmap.guide.changedElsewherePhoneNote')}</span></span>
        <button type="button" className="st-guide-load" onClick={loadLatest}>{t('roadmap.guide.loadLatest')}</button>
      </> : <>
        <span>{t('roadmap.guide.changedElsewhere')}</span>
        <Button variant="ghost" size="sm" onClick={loadLatest}>{t('roadmap.guide.loadLatest')}</Button>
      </>}
    </div>
  );
  // A press leaves focus on the button, which Safari would not: what the press brings, a line or its next act, stands
  // under the control the person used, and a phone's keyboard goes down.
  const press = (event) => {
    if (act.waits) return;
    event.currentTarget.focus({ preventScroll: true });
    act.run();
  };

  // The prose holds the note's focus: a reader scrolls it from the keyboard, and to its owner it is the guide's field
  // at rest, read-only until a press or Enter writes from it.
  const ownGuide = (
    <p ref={prose} className={`st-guide-prose${owner ? ' st-guide-prose--owner' : ''}${ringed ? ' is-ringed' : ''}`}
      tabIndex={0} role={owner ? 'textbox' : 'region'} aria-labelledby={titleId}
      aria-readonly={owner ? 'true' : undefined} aria-multiline={owner ? 'true' : undefined}
      onFocus={() => setRinged(lastPress.current === 'key')}
      onClick={owner ? (event) => {
        const selected = window.getSelection();
        if (selected && !selected.isCollapsed && event.currentTarget.contains(selected.anchorNode)) return;
        // The press's offset in the prose's one text node: caretPositionFromPoint, or Safari's caretRangeFromPoint.
        const point = document.caretPositionFromPoint?.(event.clientX, event.clientY);
        const range = point ? null : document.caretRangeFromPoint?.(event.clientX, event.clientY);
        const [node, at] = point ? [point.offsetNode, point.offset] : [range?.startContainer, range?.startOffset];
        const landed = node?.nodeType === Node.TEXT_NODE && event.currentTarget.contains(node);
        begin(phone ? 'tap' : 'click', landed ? at : text.length, landed);
      } : undefined}
      onKeyDown={owner ? (event) => {
        if (event.key !== 'Enter' || event.metaKey || event.ctrlKey || event.altKey || event.shiftKey) return;
        event.preventDefault();
        if (!event.repeat) begin('key', text.length);
      } : undefined}>
      {text}
    </p>
  );
  // A guide from above is plain text under the name of its folder or its tree, with no caret and no tint. The name goes to
  // that folder among the person's roadmaps, or into that tree, while the note reads; while it writes, leaving the draft is
  // Cancel's to ask, so the name is drawn and does not act.
  const fromAbove = above.map((from) => {
    const visit = from.folder ? () => openFolder(from.folder) : openTree && (() => openTree(from.treeId, 'guide'));
    const name = <>
      {from.folder ? <Folder size={14} strokeWidth={1.67} absoluteStrokeWidth aria-hidden /> : <OpeningGlyph face="open" size={14} />}
      <span>{from.folder ? t('roadmap.folder.guideName', { folder: from.title }) : from.title}</span>
      <ChevronRight size={14} strokeWidth={1.67} absoluteStrokeWidth aria-hidden />
    </>;
    return (
      <React.Fragment key={from.folder ?? from.treeId}>
        <div className="st-guide-from">
          {visit && !writing
            ? <button type="button" className="st-guide-from-name" onClick={visit}>{name}</button>
            : <p className="st-guide-from-name">{name}</p>}
          <p className="st-guide-from-text">{from.text}</p>
        </div>
        <span className="st-guide-divide" />
      </React.Fragment>
    );
  });
  // This tree's own guide comes last under its name, where the hint says what a press on the prose does and does it.
  const ownName = (
    <p ref={ownHead} className="st-guide-own">
      <BookOpen size={14} strokeWidth={1.67} absoluteStrokeWidth aria-hidden />
      <span>{t('roadmap.guide.thisTree', { tree: guide.roadmapTitle })}</span>
      {!writing && owner && written && (
        <span className="st-guide-hint" onClick={() => begin(phone ? 'tap' : 'click', text.length)}>
          <Pencil size={14} strokeWidth={1.67} absoluteStrokeWidth aria-hidden />
          {phone ? t('roadmap.guide.tapToEdit') : t('roadmap.guide.clickToEdit')}
        </span>
      )}
    </p>
  );

  const addGuide = owner && stacked && (
    <button ref={add} type="button" className="st-guide-add" onClick={() => begin('add', 0)}>
      {fullScreen ? <BookOpen size={20} strokeWidth={2} aria-hidden />
        : <Plus size={18} strokeWidth={1.67} aria-hidden />}
      <span>{GUIDE.add}</span>
      {fullScreen && <ChevronRight size={20} strokeWidth={2} aria-hidden />}
    </button>
  );

  const note = (
    <div className={`st-guide-seat${phone ? ' st-guide-seat--phone' : ''}`}>
      <section ref={paper} className={paperClasses.join(' ')} role="dialog" aria-modal="true"
        aria-labelledby={phone ? titleId : undefined} aria-label={phone ? undefined : title} tabIndex={-1}
        onAnimationEnd={() => setEntering(false)}
        onFocus={(event) => {
          const role = event.target.classList.contains('st-guide-close') ? 'close'
            : event.target.matches('.st-guide-pencil, .st-guide-edit') ? 'edit' : null;
          const group = event.target.closest('.st-guide-actions') ? '.st-guide-actions'
            : event.target.closest('.st-guide-status') ? '.st-guide-status' : null;
          stop.current = group
            ? { group, index: [...paper.current.querySelectorAll(`${group} button`)].indexOf(event.target) }
            : { element: event.target, role };
        }}>
        {phone && !fullScreen && <span className="st-guide-grabber" aria-hidden />}
        <header className="st-guide-heading">
          {!phone && <BookOpen size={20} strokeWidth={1.67} aria-hidden />}
          <div className="st-guide-identity">
            {phone ? <>
              <p><Subject size={14} strokeWidth={1.67} aria-hidden /><span>{subject}</span></p>
              <h2 id={titleId}>{title}</h2>
            </> : <>
              <h2 id={titleId}>{ofFolder ? title : owner ? GUIDE.title : GUIDE.authorsNote}</h2>
              <p>{ofFolder && <Folder size={14} strokeWidth={1.67} absoluteStrokeWidth aria-hidden />}<span>{subject}</span></p>
            </>}
          </div>
          {phone && !writing && owner && (written || stacked) && (
            <button type="button" className="st-guide-pencil" aria-label={written ? t('roadmap.guide.edit') : GUIDE.add}
              onClick={() => begin('pencil', text.length)}>
              <Pencil size={fullScreen ? 20 : 18} strokeWidth={1.67} aria-hidden />
            </button>
          )}
          {(!phone || !writing) && (
            <button type="button" className="st-guide-close" aria-label={LABELS.close} onClick={requestLeave}>
              <X size={fullScreen ? 20 : 18} strokeWidth={1.67} aria-hidden />
            </button>
          )}
        </header>
        <div ref={body} className="st-guide-body">
          {/* Under guides from above the note reads one stack, which scrolls as the prose does alone and takes the focus
              where this tree's text starts out of view; a tree with no guide of its own has Add guide as its block. With
              nothing above the same element stands aside, so the text stays mounted when guides from above answer. From
              744px they stay over the field while it writes, where the window has the room. */}
          {!writing && (
            <div ref={stack} className={stacked ? `st-guide-stack${ringed ? ' is-ringed' : ''}` : 'st-guide-alone'}
              {...(stacked ? { tabIndex: 0, role: 'region', 'aria-labelledby': titleId } : {})}
              onFocus={(event) => { if (event.target === event.currentTarget) setRinged(lastPress.current === 'key'); }}>
              {stacked && fromAbove}
              {stacked && (written || !fullScreen) && ownName}
              {written ? ownGuide : addGuide}
            </div>
          )}
          {contextual && (
            <div ref={context} className="st-guide-context" hidden={crowded}>
              <div className="st-guide-stack">{fromAbove}</div>
              {ownName}
            </div>
          )}
          {!phone && elsewhere}
          {writing && (
            <textarea ref={field} rows={1} className={`st-guide-field${draft.fits ? '' : ' st-guide-field--over'}${standing ? ' st-guide-field--resting' : ''}`}
              aria-labelledby={titleId} aria-describedby={describerId} value={draft.text} readOnly={saving}
              placeholder={t('roadmap.guide.placeholder')}
              onChange={(event) => {
                const { value } = event.target;
                copyAttempt.current += 1;
                setLine(null);
                setDraft((current) => current.writing(value));
              }}
              onKeyDown={(event) => {
                if (event.key !== 'Enter') return;
                // An Enter still held from the press that opened the note types nothing.
                if (event.repeat && !enterDown.current) event.preventDefault();
                else enterDown.current = true;
              }}
              onKeyUp={(event) => { if (event.key === 'Enter') enterDown.current = false; }} />
          )}
        </div>
        {!phone && !writing && owner && written && (
          <div className="st-guide-read-footer">
            <button type="button" className="st-guide-edit" aria-label={t('roadmap.guide.edit')}
              onClick={() => begin('pencil', text.length)}>
              <Pencil size={20} strokeWidth={1.67} absoluteStrokeWidth aria-hidden />
              {stacked ? t('roadmap.guide.edit') : t('roadmap.guide.clickToEdit')}
            </button>
          </div>
        )}
        {writing && <>
          {/* The phone's changed-elsewhere line stands first. Then who reads the guide and the count, or a failed
              save's line, followed by Cancel and the available act. */}
          <footer className={`st-guide-footer${standing ? ` st-guide-footer--${standing.tone ?? 'failed'}` : ''}`}>
            {phone && elsewhere}
            <div className="st-guide-closing">
              {standing ? (
                <p key={line.nth} id={describerId} className="st-guide-line" role={copied ? 'status' : 'alert'}>
                  {copied
                    ? <Check size={phone ? 16 : 20} strokeWidth={1.67} absoluteStrokeWidth aria-hidden />
                    : <AlertCircle size={phone ? 16 : 20} strokeWidth={1.67} absoluteStrokeWidth aria-hidden />}
                  <span className="st-guide-line-words"><strong>{standing.fact}</strong> <span>{standing.wayOut}</span></span>
                </p>
              ) : <>
                {!(phone && draft.counted) && <p className="st-guide-audience">{audience}</p>}
                <p id={describerId} className={`st-guide-count${draft.fits ? '' : ' st-guide-count--over'}`} aria-live="polite">
                  {draft.counted ? guideCounter(draft) : ''}
                </p>
              </>}
              <div className="st-guide-actions">
                {phone ? <>
                  <button type="button" className="st-guide-cancel" onClick={requestLeave}>{t('roadmap.common.cancel')}</button>
                  <button type="button" className={`st-guide-save${ringed ? ' is-ringed' : ''}`} aria-disabled={act.waits ? 'true' : undefined}
                    aria-busy={saving ? 'true' : undefined} aria-describedby={describerId}
                    onFocus={() => setRinged(lastPress.current === 'key')} onClick={press}>{act.label}</button>
                </> : <>
                  <Button variant="secondary" onClick={requestLeave}>{t('roadmap.common.cancel')}</Button>
                  <Button variant="primary" held={act.waits} ariaBusy={saving} describedBy={describerId}
                    onClick={press}>{act.label}</Button>
                </>}
              </div>
            </div>
          </footer>
        </>}
      </section>
      {discarding && (
        <div className="st-guide-discard">
          <div className="st-guide-discard-scrim" aria-hidden onClick={() => setDiscarding(false)} />
          <section ref={confirmation} role="alertdialog" aria-modal="true" aria-labelledby={discardId}
            aria-describedby={lossId} tabIndex={-1}>
            <h2 id={discardId}>{!phone && <BookOpen size={22} strokeWidth={1.67} aria-hidden />}{DISCARD_DRAFT.title}</h2>
            <p id={lossId}>{DISCARD_DRAFT.body}</p>
            <div>
              <Button variant="secondary" size={phone ? 'lg' : 'md'} onClick={() => setDiscarding(false)}>{DISCARD_DRAFT.keepEditing}</Button>
              <Button variant="danger" size={phone ? 'lg' : 'md'} onClick={() => {
                track('roadmap_guide', { step: 'discard', scope });
                leave();
              }}>{DISCARD_DRAFT.discard}</Button>
            </div>
          </section>
        </div>
      )}
    </div>
  );

  return createPortal(
    <div ref={layer} className={`st-guide-layer${phone ? ' st-guide-layer--phone' : ''}${fullScreen ? ' st-guide-layer--owner-phone' : ''}${entering ? ' is-entering' : ''}`} style={viewport.style}>
      {/* A double tap's second click belongs to the press that opened the sheet, so it does not close it. */}
      <div className="st-guide-backdrop" aria-hidden onClick={(event) => { if (event.detail < 2) requestLeave(); }} />
      {note}
    </div>,
    document.body,
  );
}
