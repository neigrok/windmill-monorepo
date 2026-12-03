// The step's page (P.01–P.09): one reading column centred in the room, under a step bar that sticks beneath the head,
// the whole page scrolling as one. Nested editors and pickers own their own dialogs.

import React, { useCallback, useEffect, useId, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { ArrowLeft, Check, Crosshair, Ellipsis, Link, Network, Pencil, Plus, Sparkle, SquareCheck, Trash2, Unlink, X } from 'lucide-react';
import './detail.css';
import { Button } from '../../../design-system';
import { track } from '../../../telemetry/beacon.js';
import { reportRoadmapFailure } from '../reportFailure.js';
import { hueOf } from '../theme.js';
import { hueName } from '../model/Legend.js';
import { SAFE_URL } from '../domain/roadmapRules.js';
import { readEffects } from '../model/domainReads.js';
import { handleMenuKey } from '../board/BoardControls.jsx';
import { boardFocusTarget } from '../board/traversal.js';
import { RefusedSync } from '../sync/SyncNotices.jsx';
import { useTreeDoor } from '../room/useTreeVisit.js';
import { wrapTab } from '../../../design-system/feedback/dialogFocus.js';
import { t } from '../i18n/index.js';
import {
  COLUMN_TITLES, LABELS, LINK_COPIED, STEP_DETAIL, DELETE_CONFIRM, deleteConfirm, deleteCostLine, backTo, checkedToast,
  completedOutcome, completedToast, formatCount, openTreeLabel, resetOutcome, resetPreview, treeState,
} from '../copy.js';
import { StepFacts, offersCompletion, titleOf } from './StepFacts.js';
import { StepWorkspace, LinkRow, AddRow } from './StepWorkspace.jsx';
import { StepRelations, STATE_GLYPHS } from './StepRelations.jsx';
import { TreePicker } from './TreePicker.jsx';
import { DetailFocusContext, useComposerViewport } from './composerFocus.js';
import { InlineField } from './InlineStepEditor.jsx';
import { Markdown } from '../markdown/Markdown.jsx';

// The second press of a double press on Attach comes within this; it lands where Attach was, on the step beneath.
const DOUBLE_PRESS_MS = 500;

// Only the owner receives the private layer and write actions; readers share the text, its relations and its history.
// `onNotify(message, options)` speaks in the room's toast and `onWithdraw(leaves)` takes back the toast `leaves(toast)`
// names; the page's toasts stand over a refusal, which the page shows at its top, away from the toast's seat.
// `onOpenStep(id, door)` opens another step, by its relation row (`step`) or a link in the text (`link`). `onAskCoach(id,
// opener)` is the room's Coach asked about this step, where Coach is on. `cameFrom` names the page a visit began on, which
// its first Back returns to in the roadmap's place.
export function StepDetail({
  tree,
  completed,
  completedAt,
  address,
  breakpoint,
  roadmapTitle,
  cameFrom = null,
  editable = false,
  refusal = null,
  landed = null,
  onLandedShown,
  progressBlocked = false,
  deletable = false,
  stepLink = null,
  workspace,
  workspaceActions,
  history = [],
  onOpenStep,
  onBack,
  onClose,
  onComplete,
  onReset,
  onRestore,
  onOpenInGraph,
  onSelect,
  onViewBranch,
  onDelete,
  onDeletePrompt,
  inlineEditor = null,
  onNotify,
  onWithdraw = null,
  treeActs = null,
  kindLabel = null,
  onAddStep,
  onConnect,
  onAskCoach = null,
}) {
  const { id, trail, door } = address;
  const phone = breakpoint === 'phone';
  const surface = 'document';
  const facts = useMemo(() => new StepFacts(tree, { completed, completedAt }, id), [tree, completed, completedAt, id]);
  const openTree = useTreeDoor(facts.step, 'step');
  const fieldEditor = inlineEditor?.draft?.stepId === id ? inlineEditor : null;
  const activeField = fieldEditor?.draft?.field;
  const [noteEditing, setNoteEditing] = useState(false);
  const layerRef = useRef(null);
  const scrollRef = useRef(null);
  const viewport = useComposerViewport(phone && (['label', 'description', 'prerequisites'].includes(activeField) || noteEditing), layerRef);
  const refusalRef = useRef(null);
  const refusalFocus = useRef(null);
  const originRef = useRef(null);
  const originPlace = useRef(null);
  const directLink = useRef(door === 'link');
  const deletedRef = useRef(null);
  const selectingRef = useRef(false);
  const leaveRef = useRef(null);
  const kindRef = useRef(null);
  // Returning to the same address starts a new lifetime; an old clipboard request cannot re-enter it.
  const copyScope = useMemo(() => ({ id, link: stepLink }), [id, stepLink]);
  const currentCopyScope = useRef(copyScope);
  const copyAttempt = useRef(null);
  const copyOrigin = useRef(null);
  const copyCard = useRef(null);
  const copyRetry = useRef(null);
  const copyField = useRef(null);
  const currentStep = useRef(id);
  currentStep.current = id;
  const authority = useRef({ editable, progressBlocked });
  authority.current = { editable, progressBlocked };
  const editingRef = useRef(false);
  const treeControl = useRef(null);
  const closeTreePicker = useRef(null);
  const attachedAt = useRef(-Infinity);
  const titleId = useId();
  const pickerTitleId = useId();
  const relationsId = useId();
  const copyTitleId = useId();
  const copyFieldId = useId();
  const regionId = (name) => `${relationsId}-${name}`;
  const [stepShown, setStepShown] = useState(id);
  const [discardNotice, setDiscardNotice] = useState(null);
  const [deleting, setDeleting] = useState(false);
  const [treePicker, setTreePicker] = useState(false);
  const [copyRecovery, setCopyRecovery] = useState(null);
  const [copyBusy, setCopyBusy] = useState(false);
  const [relations, setRelations] = useState(() => new Set());
  const [scrolled, setScrolled] = useState(false);
  // The description cross-fades back from its source once it has been edited, and only then.
  const [described, setDescribed] = useState(false);
  const shownField = useRef(activeField);
  useEffect(() => {
    if (shownField.current === 'description' && activeField !== 'description') setDescribed(true);
    shownField.current = activeField;
  }, [activeField]);
  originRef.current = trail[0];
  leaveRef.current = onClose;
  editingRef.current = editable && noteEditing;

  if (copyRecovery && copyRecovery.scope !== copyScope) setCopyRecovery(null);

  if (stepShown !== id) {
    setStepShown(id);
    setDeleting(false);
    setNoteEditing(false);
    setTreePicker(false);
    setRelations(new Set());
    setDescribed(false);
    attachedAt.current = -Infinity;
  }

  if (!editable) {
    if (deleting) setDeleting(false);
    if (noteEditing) setNoteEditing(false);
    if (treePicker) setTreePicker(false);
  }

  const restoreDetailFocus = useCallback((openerRef) => {
    const stepId = currentStep.current;
    const restore = () => {
      if (currentStep.current !== stepId) return;
      const layer = layerRef.current;
      if (!layer || layer.closest('[inert]')) return;
      const active = document.activeElement;
      if (active !== document.body && active?.isConnected && !layer.contains(active) && !active.closest('[inert]')) return;
      const opener = openerRef?.current;
      if (opener?.isConnected && !opener.closest('[inert]') && opener.getClientRects().length > 0) {
        opener.focus({ preventScroll: true });
        return;
      }
      if (editingRef.current) return;
      if (document.activeElement !== document.body && document.activeElement?.isConnected) return;
      const target = layer.querySelector('.st-board-step-status') ?? layer.querySelector('article');
      target?.focus({ preventScroll: true });
    };
    if (openerRef) requestAnimationFrame(restore);
    else restore();
  }, []);
  const detailFocus = useMemo(() => ({ restore: restoreDetailFocus }), [restoreDetailFocus]);

  useLayoutEffect(() => {
    currentCopyScope.current = copyScope;
    return () => { currentCopyScope.current = null; };
  }, [copyScope]);

  const notice = editable ? discardNotice ?? refusal : null;
  const refusalShown = Boolean(notice);
  useEffect(() => {
    refusalFocus.current = null;
    if (!refusalShown) return undefined;
    const followFocus = (event) => { refusalFocus.current = refusalRef.current?.contains(event.target) ? document.activeElement : null; };
    document.addEventListener('focusin', followFocus);
    document.addEventListener('pointerdown', followFocus, true);
    return () => {
      document.removeEventListener('focusin', followFocus);
      document.removeEventListener('pointerdown', followFocus, true);
    };
  }, [refusalShown, id]);

  // A landing line (§6) is shown as the page opens on its step; the room clears it from the device's note once.
  const landedShown = useRef(onLandedShown);
  landedShown.current = onLandedShown;
  useEffect(() => {
    if (landed) landedShown.current?.();
  }, [id, landed]);

  useLayoutEffect(() => {
    if (refusalShown || !refusalFocus.current) return;
    const previousFocus = refusalFocus.current;
    refusalFocus.current = null;
    const layer = layerRef.current;
    if (!editable || layer.closest('[inert]')) return;
    const active = document.activeElement;
    if (active !== document.body && active?.isConnected && active !== previousFocus) return;
    layer.querySelector('.st-board-step-status')?.focus();
  }, [refusalShown, editable]);

  // Where the card the page opened from stood on the Board, so closing can land beside it once the card has moved away.
  useLayoutEffect(() => {
    const card = document.querySelector(`.st-view-layer--board .st-board-card[data-step-id="${CSS.escape(originRef.current ?? '')}"]`);
    const box = card?.getBoundingClientRect();
    originPlace.current = box && box.height > 0 ? { column: card.closest('[data-column]')?.dataset.column, y: (box.top + box.bottom) / 2 } : null;
  }, []);

  useEffect(() => {
    const root = layerRef.current?.closest('.st-root');
    return () => {
      currentStep.current = null;
      const returnTo = originRef.current;
      requestAnimationFrame(() => {
        if (selectingRef.current || (root && !root.isConnected)) return;
        const active = document.activeElement;
        if (active !== document.body && active?.isConnected && !active.closest('[inert]')) return;
        if (directLink.current && root?.isConnected) {
          root.querySelector('.st-roadmap-identity')?.focus({ preventScroll: true });
          return;
        }
        const board = document.querySelector('.st-view-layer--board.is-active');
        if (!board || board.closest('[inert]')) return;
        boardFocusTarget(board, {
          preferredId: deletedRef.current === null ? returnTo : null,
          excludeId: deletedRef.current,
          near: originPlace.current,
        })?.focus({ preventScroll: true });
      });
    };
  }, []);

  useLayoutEffect(() => {
    if (!copyRecovery || currentCopyScope.current !== copyRecovery.scope || copyCard.current?.closest('[inert]')) return;
    if (!copyRecovery.revealed && (!copyRecovery.focusOnShow || editingRef.current)) return;
    (copyRecovery.revealed ? copyField : copyRetry).current?.focus();
  }, [copyRecovery]);

  useEffect(() => {
    const layer = layerRef.current;
    if (layer.closest('[inert]') || editingRef.current) return;
    layer.querySelector('article').focus({ preventScroll: true });
    scrollRef.current.scrollTop = 0;
  }, [id]);

  useEffect(() => {
    if (door !== 'back') track('roadmap_board_step_open', { surface, column: facts.column, door });
  }, [id, door]);

  useEffect(() => { restoreDetailFocus(null); }, [facts.column, restoreDetailFocus]);

  const act = (action, extra = {}) => track('roadmap_board_step_action', { surface, action, ...extra });

  // Complete and Reset change the step in place and keep focus on its state; the room's toast says what moved and holds
  // its Undo for six seconds. An Undo pressed while progress waits on its baseline writes nothing and the same offer is made again;
  // the toast leaves once the mark it speaks of is gone by any other way.
  const offered = useRef(null);
  const offerUndo = (line, before, offer) => {
    offered.current = offer;
    onNotify(line, { act: 'complete', overRefusal: true, offer, focusTarget: layerRef.current?.querySelector('.st-board-step-status'), action: { label: LABELS.undo, run: () => {
      if (!authority.current.editable) return;
      if (authority.current.progressBlocked) {
        offerUndo(line, before, offer);
        return;
      }
      try {
        if (onRestore(offer.id, before) === false) return;
        act('undo');
      } catch (error) {
        reportRoadmapFailure('roadmap-step-restore', error);
      }
    } } });
  };
  // A render judges only the offer standing when it was drawn: its effect can run after a press has made a newer one.
  const standing = offered.current;
  useEffect(() => {
    if (!standing || offered.current !== standing || standing.id !== id || standing.marked === facts.marked) return;
    offered.current = null;
    onWithdraw?.((toast) => toast.offer === standing);
  }, [facts.marked, id]);
  const complete = () => {
    if (!authority.current.editable || progressBlocked || currentStep.current !== id) return;
    const before = { completed, completedAt };
    const fromSubtasks = offersCompletion(workspace ?? { subtasks: [] }, facts);
    if (onComplete(id) === false) return;
    act(fromSubtasks ? 'completeFromSubtasks' : 'complete');
    offerUndo(completedOutcome({ unlocked: facts.opens.map(titleOf) }) ?? completedToast({ step: titleOf(facts.step) }), before, { id, marked: true });
  };
  const reset = () => {
    if (!authority.current.editable || progressBlocked || currentStep.current !== id) return;
    const before = { completed, completedAt };
    if (onReset(id) === false) return;
    act('reset');
    offerUndo(resetOutcome({ relocked: facts.relocks }) ?? t('roadmap.step.resetToast', { step: titleOf(facts.step) }), before, { id, marked: false });
  };
  // A phone's check of a subtask is said in the toast with its Undo, which unchecks it again.
  const checked = (item) => {
    if (!phone || item.done) return;
    onNotify(checkedToast({ item: item.label }), { act: 'complete', overRefusal: true, action: { label: LABELS.undo, run: () => {
      workspaceActions.onToggleSubtask(id, item.id);
      track('roadmap_board_workspace', { action: 'undo' });
    } } });
  };

  const restoreCopyFocus = () => {
    for (const control of [copyOrigin.current?.control, copyOrigin.current?.menu]) {
      if (!control?.isConnected || control.closest('[inert]') || !control.getClientRects().length) continue;
      control.focus({ preventScroll: true });
      return;
    }
  };
  const dismissCopyRecovery = () => {
    if (copyAttempt.current) copyAttempt.current.dismissed = true;
    setCopyRecovery(null);
    act('copyLinkRecovery', { step: 'dismiss' });
    restoreCopyFocus();
  };
  const copyLink = async (control, menu) => {
    if (!stepLink || currentCopyScope.current !== copyScope || copyAttempt.current) return;
    const attempt = { scope: copyScope, focusOnFailure: true, dismissed: false };
    copyAttempt.current = attempt;
    setCopyBusy(true);
    if (control) copyOrigin.current = { control, menu };
    if (copyRecovery) act('copyLinkRecovery', { step: 'retry' });
    let copiedLink = false;
    try {
      await navigator.clipboard.writeText(copyScope.link);
      copiedLink = true;
    } catch (error) {
      if (error?.name !== 'NotAllowedError' && error?.name !== 'SecurityError') reportRoadmapFailure('roadmap-step-copy', error);
    }
    copyAttempt.current = null;
    act('copyLink', { outcome: copiedLink ? 'ok' : 'failed' });
    if (!currentCopyScope.current) return;
    setCopyBusy(false);
    if (currentCopyScope.current !== attempt.scope || attempt.dismissed) return;
    if (copiedLink) {
      if (copyCard.current?.contains(document.activeElement)) restoreCopyFocus();
      setCopyRecovery(null);
      onNotify(LINK_COPIED, { overRefusal: true });
      return;
    }
    if (copyRecovery) return;
    setCopyRecovery({ scope: copyScope, revealed: false, focusOnShow: attempt.focusOnFailure });
    act('copyLinkRecovery', { step: 'shown' });
  };

  // The ⋯ takes focus back once the tree's picker has gone, or a tree was detached from it.
  const returnToTree = () => requestAnimationFrame(() => {
    if (currentStep.current !== id) return;
    const active = document.activeElement;
    if (active !== document.body && active?.isConnected && !layerRef.current?.contains(active)) return;
    treeControl.current?.focus({ preventScroll: true });
  });
  const closePicker = () => {
    setTreePicker(false);
    returnToTree();
  };
  // `chosen` is the picker's row of the tree to open, or null to open none.
  const setTree = (chosen) => treeActs.set(id, chosen);
  const swallowSecondPress = (event) => {
    if (event.detail < 2 || performance.now() - attachedAt.current > DOUBLE_PRESS_MS) return;
    event.preventDefault();
    event.stopPropagation();
  };
  // A step that owns a subtree opens it for good: no pointer is attached to it, changed or detached.
  const treeVerbs = editable && treeActs && !facts.opening?.owned;
  const chooseTree = () => {
    track('roadmap_tree_attach', { step: 'open', band: breakpoint, view: treeActs.view, place: treeActs.trees.place });
    setTreePicker(true);
  };
  closeTreePicker.current = treePicker && treeVerbs ? closePicker : null;
  const picker = treePicker && treeVerbs ? (
    <TreePicker
      step={titleOf(facts.step)}
      treeId={tree.treeId}
      standing={facts.opening?.treeId ?? ''}
      attachment={(complete) => readEffects(tree, [id], { completed }, { attach: { complete } }).attachRelocks}
      trees={treeActs.trees}
      layout={phone ? 'phone' : 'page'}
      headingId={pickerTitleId}
      band={breakpoint}
      view={treeActs.view}
      onAttach={(chosen) => {
        if (!setTree(chosen).ok) return false;
        attachedAt.current = performance.now();
        closePicker();
        return true;
      }}
      onLapse={treeActs.lapsed}
      onCancel={closePicker}
    />
  ) : null;

  const openInGraph = () => {
    selectingRef.current = true;
    act('openInGraph');
    onOpenInGraph(id);
  };
  const askCoach = onAskCoach ? (door, opener) => {
    act('askCoach', { door });
    onAskCoach(id, opener);
  } : null;

  // ⋯ by role and width (P.08): the tablet band's Add step and Connect first, then Copy link, Select on a phone, the
  // tree's verbs and Delete step. A reader has no ⋯: Copy link stands in the bar.
  const menuItems = editable ? [
    onAddStep && { label: t('roadmap.tablet.addStep'), icon: Plus, run: () => { act('addStep'); onAddStep(id); } },
    onConnect && { label: t('roadmap.tablet.connect'), icon: Network, run: () => { act('connect'); onConnect(id); } },
    stepLink && { label: STEP_DETAIL.copyLink, icon: Link, disabled: copyBusy, run: copyLink },
    onSelect && {
      label: STEP_DETAIL.select, icon: SquareCheck,
      run: () => {
        selectingRef.current = true;
        act('select');
        onSelect(id);
      },
    },
    treeVerbs && !facts.opening && { label: t('roadmap.treePicker.title'), icon: Network, run: chooseTree },
    treeVerbs && facts.opening && { label: t('roadmap.tree.menu.change'), icon: Network, run: chooseTree },
    treeVerbs && facts.opening && {
      label: t('roadmap.tree.menu.detach'), icon: Unlink,
      run: () => {
        setTree(null);
        returnToTree();
      },
    },
    deletable && {
      label: STEP_DETAIL.deleteStep, icon: Trash2, danger: true,
      run: () => {
        act('delete');
        setDeleting(true);
      },
    },
  ].filter(Boolean) : [];

  const onKeyDown = (event) => {
    if (event.key !== 'Escape' || event.defaultPrevented || event.currentTarget.closest('[inert]')) return;
    event.preventDefault();
    event.stopPropagation();
    if (closeTreePicker.current) { closeTreePicker.current(); return; }
    if (fieldEditor?.active) {
      if (activeField === 'description') fieldEditor.save();
      else fieldEditor.host.cancel();
      return;
    }
    if (copyRecovery) { dismissCopyRecovery(); return; }
    leaveRef.current();
  };
  const cancelDelete = () => { setDeleting(false); onDeletePrompt?.('cancel'); };
  const confirm = deleting ? {
    title: deleteConfirm({ step: titleOf(facts.step) }),
    cost: deleteCostLine(readEffects(tree, [id]).follow.length),
    cancel: cancelDelete,
    remove: () => {
      onDeletePrompt?.('confirm');
      deletedRef.current = id;
      setDeleting(false);
      onDelete(id);
    },
  } : null;
  const toggleRelation = (name, how = 'line') => {
    const opening = !relations.has(name) || how === 'count';
    if (opening) act('relation', { relation: name, door: how });
    setRelations((shown) => {
      const next = new Set(shown);
      if (opening) next.add(name);
      else next.delete(name);
      return next;
    });
    if (how === 'count') requestAnimationFrame(() => document.getElementById(regionId(name))?.scrollIntoView({ block: 'nearest' }));
  };

  const start = (field) => (event) => inlineEditor.start(facts.step, field, event.currentTarget);
  const previous = trail.length > 1 ? tree.nodesById.get(trail[trail.length - 2]) : null;
  const backLabel = previous ? titleOf(previous) : cameFrom ?? roadmapTitle;
  const kindWord = kindLabel || hueName(facts.step.color);
  // A `?step=` link in the text opens its step as a link does.
  const stepLinks = { canOpen: (target) => tree.nodesById.has(target), open: (target) => onOpenStep(target, 'link') };
  const description = facts.step.description?.trim() ?? '';
  const links = (facts.step.links ?? []).filter((link) => SAFE_URL.test(link.url));
  const editing = editable && inlineEditor;
  const verb = <StepVerb facts={facts} editable={editable} phone={phone} progressBlocked={progressBlocked} onComplete={complete} onReset={reset} onOpenTree={openTree} />;
  const hasVerb = stepVerbOf(facts, editable, openTree) !== null;
  const discard = async () => {
    if (discardNotice) return;
    setDiscardNotice(notice);
    try { await notice.onDiscard(); }
    finally { setDiscardNotice(null); }
  };
  const preserveInteractionFocus = () => { if (copyAttempt.current) copyAttempt.current.focusOnFailure = false; };
  return (
    <DetailFocusContext.Provider value={detailFocus}>
      <div ref={layerRef} style={viewport.style} className={`st-board-step-layer st-step-page${phone ? ' is-phone' : ''}`} onClickCapture={swallowSecondPress} onKeyDown={onKeyDown}
        onPointerDownCapture={preserveInteractionFocus} onKeyDownCapture={preserveInteractionFocus} onFocusCapture={preserveInteractionFocus}>
        <div ref={scrollRef} className="st-step-page-scroll" onScroll={(event) => setScrolled(event.currentTarget.scrollTop > 0)}>
          <nav className={`st-step-bar${scrolled ? ' is-scrolled' : ''}`} aria-label={t('roadmap.step.bar')}>
            <button type="button" className="st-step-back" aria-label={backTo({ screen: backLabel })} onClick={onBack}>
              <ArrowLeft size={16} aria-hidden /><span>{backLabel}</span>
            </button>
            <div className="st-step-corner">
              {onOpenInGraph && <button type="button" className="st-step-graph" aria-label={phone ? STEP_DETAIL.openInGraph : undefined} onClick={openInGraph}>
                <Crosshair size={16} aria-hidden />{!phone && <span>{STEP_DETAIL.openInGraph}</span>}
              </button>}
              {menuItems.length > 0 && <StepMenu items={menuItems} phone={phone} confirm={!phone ? confirm : null} control={treeControl} />}
              {!editable && stepLink && <button type="button" className="st-step-icon" aria-label={STEP_DETAIL.copyLink} aria-disabled={copyBusy || undefined}
                onClick={(event) => { if (!copyBusy) copyLink(event.currentTarget); }}><Link size={16} aria-hidden /></button>}
              <button type="button" className="st-step-icon" aria-label={STEP_DETAIL.close} onClick={onClose}><X size={16} aria-hidden /></button>
            </div>
          </nav>
          <div className="st-step-copy-anchor">
            <span className="st-step-announcement" role="status" aria-live="polite" aria-atomic="true">{copyRecovery ? t('roadmap.step.copyFailed') : ''}</span>
            {copyRecovery && <section ref={copyCard} className="st-step-copy-recovery" aria-labelledby={copyTitleId}
              onKeyDown={(event) => {
                if (event.key !== 'Escape' || event.defaultPrevented) return;
                event.preventDefault();
                event.stopPropagation();
                dismissCopyRecovery();
              }}>
              <header>
                <h3 id={copyTitleId}>{t('roadmap.step.copyFailed')}</h3>
                <button type="button" className="st-step-icon" aria-label={t('roadmap.common.close')} onClick={dismissCopyRecovery}><X size={16} aria-hidden /></button>
              </header>
              <p>{copyRecovery.revealed ? t('roadmap.step.copyManually') : t('roadmap.step.copyRecovery')}</p>
              {copyRecovery.revealed && <>
                <label htmlFor={copyFieldId}>{t('roadmap.step.currentLink')}</label>
                <input ref={copyField} id={copyFieldId} type="text" readOnly value={copyScope.link} spellCheck={false} />
              </>}
              <div className="st-step-copy-actions">
                <button ref={copyRetry} type="button" className="st-step-button" aria-disabled={copyBusy} onClick={(event) => {
                  event.currentTarget.focus({ preventScroll: true });
                  copyLink();
                }}>{t('roadmap.common.tryAgain')}</button>
                <button type="button" className="st-step-button" onClick={() => {
                  if (copyRecovery.revealed) {
                    copyField.current.focus();
                    copyField.current.select();
                    act('copyLinkRecovery', { step: 'select' });
                    return;
                  }
                  setCopyRecovery({ ...copyRecovery, revealed: true });
                  act('copyLinkRecovery', { step: 'reveal' });
                }}>{copyRecovery.revealed ? t('roadmap.step.selectLink') : t('roadmap.step.showLink')}</button>
              </div>
            </section>}
          </div>
          <article className={`st-step-article${activeField ? ' has-inline-editor' : ''}`} data-step-document-id={id} aria-labelledby={titleId} tabIndex={-1}>
            {refusalShown && <div ref={refusalRef} className="st-step-refusal" onClickCapture={() => { refusalFocus.current = document.activeElement; }}>
              <RefusedSync band={phone ? 'phone' : breakpoint} {...notice} onDiscard={discard} disabled={Boolean(discardNotice)} />
            </div>}
            {landed && <p className="st-step-landed">{landed}</p>}
            <header className="st-step-head">
              {activeField === 'label'
                ? <><span id={titleId} className="st-step-announcement">{titleOf(facts.step)}</span><InlineField editor={fieldEditor} field="label" /></>
                : <h2 id={titleId} aria-label={titleOf(facts.step)} className="st-step-title" tabIndex={-1}>
                  {editing ? <button type="button" className="st-step-title-trigger" data-step-field="label" aria-label={t('roadmap.inline.editName')} onClick={start('label')}>
                    {titleOf(facts.step)}<Pencil size={16} aria-hidden />
                  </button> : titleOf(facts.step)}
                </h2>}
              <div className="st-step-meta-row">
                <div className="st-step-meta">
                  <StepState facts={facts} />
                  <span className="st-step-meta-dot" aria-hidden>·</span>
                  <span className="st-step-meta-kind-anchor">
                    {editing ? (
                      <button ref={kindRef} type="button" className="st-step-meta-kind" data-step-field="color" aria-haspopup="menu" aria-expanded={activeField === 'color'}
                        aria-label={t('roadmap.step.kindLabel', { kind: kindWord })}
                        onClick={(event) => (activeField === 'color' ? fieldEditor.host.cancel() : start('color')(event))}>
                        <i className="st-step-meta-kind-dot" style={{ background: hueOf(facts.step.color).base }} aria-hidden />{kindWord}
                      </button>
                    ) : <span className="st-step-meta-kind"><i className="st-step-meta-kind-dot" style={{ background: hueOf(facts.step.color).base }} aria-hidden />{kindWord}</span>}
                    {activeField === 'color' && <InlineField editor={fieldEditor} field="color" anchor={kindRef} />}
                  </span>
                  <StepCount facts={facts} workspace={editable ? workspace : null} requiresId={regionId('requires')} requiresOpen={relations.has('requires')}
                    onOpenRequires={() => toggleRelation('requires', 'count')} />
                </div>
                {!phone && verb}
              </div>
            </header>

            <div className="st-step-text">
              {activeField === 'description' ? <InlineField editor={fieldEditor} field="description" />
                : description ? (
                  <div className={`st-step-description${editing ? ' st-step-editable' : ''}${described ? ' st-step-fade' : ''}`} onClick={editing ? (event) => {
                    if (event.target.closest('a, button') || !window.getSelection()?.isCollapsed) return;
                    inlineEditor.start(facts.step, 'description', event.currentTarget.querySelector('[data-step-field="description"]'));
                  } : undefined}>
                    <Markdown source={description} className="st-step-prose" step={stepLinks} />
                    {editing && <button type="button" className="st-step-pencil" data-step-field="description" aria-label={t('roadmap.inline.editDescription')} onClick={start('description')}>
                      <Pencil size={16} aria-hidden />
                    </button>}
                  </div>
                ) : editing && <AddRow label={t('roadmap.inline.noDescription')} field="description" onClick={start('description')} />}
              {links.length > 0 && <ul className="st-step-links" aria-label={t('roadmap.step.stepLinks')}>{links.map((link, index) => (
                <li key={`${index}-${link.url}`} className="st-step-link-row"><LinkRow url={link.url} label={link.label} /></li>
              ))}</ul>}
            </div>

            {editable && <StepWorkspace key={id} nodeId={id} workspace={workspace} actions={workspaceActions} writable={() => authority.current.editable} stepLinks={stepLinks}
              onEditing={setNoteEditing} onEditNote={() => act('editNote')} onChecked={checked} />}

            <StepRelations facts={facts} history={history} open={relations} regionId={regionId} onToggle={toggleRelation} onOpenStep={onOpenStep}
              requirements={editing ? {
                editor: activeField === 'prerequisites' ? <InlineField editor={fieldEditor} field="prerequisites" /> : null,
                trigger: <AddRow label={t('roadmap.inline.editPrerequisites')} icon={Pencil} field="prerequisites" onClick={start('prerequisites')} />,
              } : null}
              onShowOnBoard={editable && facts.column !== 'locked' ? () => { act('viewBranch'); onViewBranch(id); } : null}
              onAskCoach={askCoach && ((opener) => askCoach('line', opener))} />
          </article>
          {phone && hasVerb && (
            <div className="st-step-reach-band">
              {askCoach && <button type="button" className="st-step-band-coach" aria-label={t('roadmap.step.askCoachAbout')} onClick={(event) => askCoach('band', event.currentTarget)}>
                <Sparkle size={20} aria-hidden />
              </button>}
              {verb}
            </div>
          )}
        </div>
        {phone && confirm && <DeleteConfirmation confirm={confirm} phone />}
        {picker && <div className="st-step-picker-host" onPointerDown={(event) => { if (event.target === event.currentTarget) { event.preventDefault(); closePicker(); } }}>{picker}</div>}
      </div>
    </DetailFocusContext.Provider>
  );
}

// The step's state as the meta line opens with it, in ink: the focus target after Complete, Reset and their Undo.
function StepState({ facts }) {
  const Glyph = STATE_GLYPHS[facts.column];
  return (
    <span className={`st-board-step-status st-board-step-status--${facts.column}`} tabIndex={-1}>
      <Glyph size={16} aria-hidden /><strong>{COLUMN_TITLES[facts.column]}</strong>
    </span>
  );
}

// The meta line's count (P.09): what a locked step still owes, which opens Requires; how far the tree a step opens is;
// else, to its owner, the subtasks still to go.
function StepCount({ facts, workspace, requiresId, requiresOpen, onOpenRequires }) {
  const dot = <span className="st-step-meta-dot" aria-hidden>·</span>;
  if (facts.column === 'locked') {
    return <>{dot}<button type="button" className="st-step-count st-step-count--needs" aria-controls={requiresId} aria-expanded={requiresOpen}
      aria-label={t('roadmap.step.stepsLeft', { count: facts.toGo, shown: formatCount(facts.toGo) })} onClick={onOpenRequires}>
      {t('roadmap.step.toGo', { count: facts.toGo, shown: formatCount(facts.toGo) })}
    </button></>;
  }
  const state = facts.opening ? treeState(facts.opening, facts.roadmap) : null;
  if (state) return <>{dot}<span className="st-step-count"><Network size={16} aria-hidden />{state}</span></>;
  const subtasks = workspace?.subtasks ?? [];
  if (facts.column !== 'upNext' || subtasks.length === 0) return null;
  const left = subtasks.filter((item) => !item.done).length;
  if (left === 0) return <>{dot}<span className="st-step-count"><SquareCheck size={16} aria-hidden />{STEP_DETAIL.subtaskOffer.body}</span></>;
  return <>{dot}<span className="st-step-count">
    <SquareCheck size={16} aria-hidden /><span aria-hidden>{t('roadmap.step.toGo', { count: left, shown: formatCount(left) })}</span>
    <span className="st-step-hidden">{t('roadmap.step.subtasksLeft', { count: left, shown: formatCount(left) })}</span>
  </span></>;
}

// The step's one verb: the way into the tree it opens, Complete on a step up next, Reset on a done one; a locked step has
// none, and a reader only the way into a subtree the step owns.
function stepVerbOf(facts, editable, openTree) {
  if (!facts.takesMark) return openTree && (editable || facts.opening?.owned) ? 'tree' : null;
  if (!editable) return null;
  return { upNext: 'complete', done: 'reset', locked: null }[facts.column];
}

function StepVerb({ facts, editable, phone, progressBlocked, onComplete, onReset, onOpenTree }) {
  const [previewing, setPreviewing] = useState(false);
  const previewId = useId();
  const verb = stepVerbOf(facts, editable, onOpenTree);
  if (verb === 'tree') {
    const forward = facts.opening.workable && facts.column === 'upNext';
    return (
      <button key="tree" type="button" className={`st-step-verb${forward ? ' st-step-verb--ink' : ''}`} onClick={onOpenTree}>
        <Network size={16} aria-hidden />{openTreeLabel(facts.opening)}
      </button>
    );
  }
  if (verb === 'complete') {
    return (
      <button key="complete" type="button" className="st-step-verb st-step-verb--ink" disabled={progressBlocked} onClick={onComplete}>
        <Check size={16} aria-hidden />{STEP_DETAIL.complete}
      </button>
    );
  }
  if (verb === 'reset') {
    const preview = previewing ? resetPreview({ relocked: facts.relocks }) : null;
    return (
      <span key="reset" className="st-step-verb-anchor">
        <button type="button" className="st-step-verb" disabled={progressBlocked} onClick={onReset} aria-describedby={preview ? previewId : undefined}
          onPointerEnter={phone ? undefined : () => setPreviewing(true)} onPointerLeave={() => setPreviewing(false)}
          onFocus={() => setPreviewing(true)} onBlur={() => setPreviewing(false)}>
          {STEP_DETAIL.reset}
        </button>
        {preview && <span id={previewId} role="tooltip" className="st-step-tooltip">{preview}</span>}
      </span>
    );
  }
  return null;
}

// ⋯: a popover under it from 744px, a bottom sheet on a phone. It closes on a choice, on Escape (focus back on ⋯), on a
// press outside it and on focus landing apart from it, as when a key of the room opens Coach.
function StepMenu({ items, phone, confirm, control }) {
  const [open, setOpen] = useState(false);
  const box = useRef(null);
  const list = useRef(null);
  const opener = useRef(null);

  useEffect(() => {
    if (!open) return undefined;
    list.current.querySelector('[role="menuitem"]')?.focus();
    const away = (event) => { if (!box.current?.contains(event.target) && !list.current?.contains(event.target)) setOpen(false); };
    // WebKit moves focus to what holds the menu as an item is pressed, which is no leaving.
    const apart = (event) => {
      const inside = box.current?.contains(event.target) || list.current?.contains(event.target);
      if (!inside && !event.target.contains?.(list.current)) setOpen(false);
    };
    window.addEventListener('pointerdown', away);
    window.addEventListener('focusin', apart);
    return () => {
      window.removeEventListener('pointerdown', away);
      window.removeEventListener('focusin', apart);
    };
  }, [open]);

  const close = () => {
    setOpen(false);
    opener.current.focus();
  };
  const onKeyDown = (event) => {
    if (phone && event.key === 'Tab') {
      wrapTab(event, list.current);
      return;
    }
    handleMenuKey(event, { root: list.current, onEscape: close, onTab: () => setOpen(false) });
  };
  const rows = items.map((item) => (
    <button
      key={item.label}
      type="button"
      role="menuitem"
      aria-disabled={item.disabled || undefined}
      className={`st-step-menu-item${item.danger ? ' st-step-menu-item--danger' : ''}`}
      onClick={(event) => {
        if (item.disabled) return;
        setOpen(false);
        opener.current.focus();
        item.run(event.currentTarget, opener.current);
      }}
    >
      <item.icon size={16} aria-hidden />
      {item.label}
    </button>
  ));

  return (
    <div className="st-step-menu" ref={box}>
      <button
        ref={(element) => {
          opener.current = element;
          control.current = element;
        }}
        type="button"
        className="st-step-icon"
        aria-label={STEP_DETAIL.more}
        aria-haspopup="menu"
        aria-expanded={open}
        onClick={() => setOpen((shown) => !shown)}
      >
        <Ellipsis size={16} aria-hidden />
      </button>
      {confirm && <DeleteConfirmation confirm={confirm} />}
      {open && !phone && <div ref={list} className="st-step-menu-list" role="menu" onKeyDown={onKeyDown}>{rows}</div>}
      {open && phone && (
        <div className="st-step-sheet-layer">
          <div className="st-step-sheet-scrim" aria-hidden onClick={() => setOpen(false)} />
          <div ref={list} className="st-step-sheet" role="menu" aria-label={STEP_DETAIL.more} onKeyDown={onKeyDown}>
            <span className="st-step-sheet-grabber" aria-hidden />
            {rows}
          </div>
        </div>
      )}
    </div>
  );
}

// Delete's question: anchored to ⋯ from 744px, a bottom sheet over a scrim on a phone, where Cancel is the widest target
// and Delete the secondary slot. Everything else is inert while it asks; Escape cancels.
function DeleteConfirmation({ confirm, phone = false }) {
  const ref = useRef(null);
  const title = useId();
  const description = useId();
  useEffect(() => {
    const opener = document.activeElement;
    ref.current.querySelector('button').focus();
    const hidden = [];
    let branch = ref.current;
    while (branch.parentElement && !branch.classList.contains('st-board-step-layer')) {
      for (const sibling of branch.parentElement.children) {
        if (sibling === branch || sibling.inert) continue;
        sibling.inert = true;
        hidden.push(sibling);
      }
      branch = branch.parentElement;
    }
    const away = (event) => {
      if (ref.current.contains(event.target)) return;
      event.preventDefault();
      event.stopPropagation();
      confirm.cancel();
    };
    document.addEventListener('pointerdown', away, true);
    return () => {
      document.removeEventListener('pointerdown', away, true);
      for (const element of hidden) element.inert = false;
      if (opener?.isConnected) opener.focus();
    };
  }, []);
  return (
    <div className={phone ? 'st-step-confirm-overlay' : undefined}>
      <div ref={ref} className={`st-step-confirm${phone ? ' st-step-confirm--phone' : ''}`} role="alertdialog" aria-modal="true" aria-labelledby={title} aria-describedby={description}
        onKeyDown={(event) => {
          if (event.key === 'Escape') {
            event.preventDefault();
            event.stopPropagation();
            confirm.cancel();
            return;
          }
          wrapTab(event, ref.current);
        }}>
        <h3 id={title}>{confirm.title}</h3>
        <p id={description}>{confirm.cost}</p>
        <div className="st-step-confirm-buttons">
          <Button variant="secondary" size={phone ? 'lg' : 'sm'} full={phone} onClick={confirm.cancel}>{DELETE_CONFIRM.cancel}</Button>
          <Button variant="danger" size={phone ? 'lg' : 'sm'} onClick={confirm.remove}>{DELETE_CONFIRM.delete}</Button>
        </div>
      </div>
    </div>
  );
}
