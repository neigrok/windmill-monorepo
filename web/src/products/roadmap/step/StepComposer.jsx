import React, { useEffect, useId, useLayoutEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { AlertCircle, ChevronDown } from 'lucide-react';
import { Button } from '../../../design-system';
import { track } from '../../../telemetry/beacon.js';
import { kindChoices } from '../model/Legend.js';
import { PrerequisiteChoices, StepDraft } from './StepDraft.js';
import { PrerequisitePicker } from './PrerequisitePicker.jsx';
import { KindChoice } from '../board/BoardControls.jsx';
import { coverBeneath, useComposerFocus, useComposerViewport } from './composerFocus.js';
import { DiscardDraft } from './DiscardDraft.jsx';
import { COLUMN_TITLES, COMPOSER, SAVE_FAILURE, STEP_DETAIL, prerequisiteNames } from '../copy.js';
import './composer.css';

// The column a new step will land in, drawn in Lucide's geometry in currentColor.
const placementGlyph = (children) => () => (
  <svg width={18} height={18} viewBox="0 0 18 18" fill="none" stroke="currentColor" strokeWidth={1.35} strokeLinecap="round" strokeLinejoin="round" aria-hidden>
    {children}
  </svg>
);
const PLACEMENT_GLYPHS = {
  done: placementGlyph(<path d="M15 4.5L6.75 12.75L3 9" />),
  upNext: placementGlyph(<circle cx="9" cy="9" r="6" strokeWidth={1.5} />),
  locked: placementGlyph(<>
    <path d="M3.75 8.25H14.25C15.0784 8.25 15.75 8.92157 15.75 9.75V15C15.75 15.8284 15.0784 16.5 14.25 16.5H3.75C2.92157 16.5 2.25 15.8284 2.25 15V9.75C2.25 8.92157 2.92157 8.25 3.75 8.25Z" />
    <path d="M5.25 8.25V5.25C5.25 4.25544 5.64509 3.30161 6.34835 2.59835C7.05161 1.89509 8.00544 1.5 9 1.5C9.99456 1.5 10.9484 1.89509 11.6517 2.59835C12.3549 3.30161 12.75 4.25544 12.75 5.25V8.25" />
  </>),
};

export function StepComposer({ tree, completed, legend, band, onCreate, onClose, savingBlocked = false }) {
  const phone = band === 'phone';
  const mode = 'create';
  const eventName = 'roadmap_board_create';
  const viewport = useComposerViewport(phone);
  const [stored, setDraft] = useState(() => new StepDraft());
  const [picker, setPicker] = useState(null);
  const [discard, setDiscard] = useState(false);
  const [failed, setFailed] = useState(false);
  const [nameError, setNameError] = useState(null);
  const request = useRef(null);
  const dialog = useRef(null);
  const layer = useRef(null);
  const revalidationReported = useRef(null);
  const name = useRef(null);
  const needs = useRef(null);
  const returnToNeeds = useRef(false);
  const titleId = useId();
  const pickerTitleId = useId();
  const nameId = useId();
  const errorId = useId();
  const descriptionId = useId();
  const focus = useComposerFocus(dialog, !discard, { preserveOutsideFocus: true });
  const draft = stored.reconcile(tree);
  const choices = tree.nodes.length > 0 ? picker?.reconcile(tree, completed) ?? null : null;
  const pickerOpen = choices !== null;
  const widePickerLayout = viewport.panelFits ? 'panel' : 'page';
  const pickerLayout = phone ? 'phone' : widePickerLayout;
  const pickerPage = pickerOpen && pickerLayout !== 'panel';
  const placement = draft.placement(tree, completed);
  const PlacementIcon = PLACEMENT_GLYPHS[placement.column] ?? PLACEMENT_GLYPHS.upNext;
  const kinds = kindChoices(legend);
  const prerequisiteLabels = draft.prerequisites.map((id) => {
    const label = tree.nodesById.get(id).label;
    return label?.trim() ? label : STEP_DETAIL.unnamed;
  });

  if (draft !== stored) {
    setDraft(draft);
    request.current = null;
    setFailed(false);
  }
  if (choices !== picker) {
    setPicker(choices);
    if (!choices) returnToNeeds.current = true;
  }

  useLayoutEffect(() => coverBeneath(layer.current), []);

  const revalidation = choices?.revalidated.map((row) => row.id).join(',') || null;
  useEffect(() => {
    if (revalidation && revalidation !== revalidationReported.current) {
      track('roadmap_board_picker', { step: 'revalidated', mode });
    }
    revalidationReported.current = revalidation;
  }, [revalidation, mode]);

  useLayoutEffect(() => {
    if (pickerOpen || !returnToNeeds.current) return;
    returnToNeeds.current = false;
    needs.current?.focus({ preventScroll: true });
  }, [pickerOpen]);

  const closePicker = () => {
    returnToNeeds.current = true;
    setPicker(null);
  };
  const cancel = () => {
    if (draft.dirty) {
      setDiscard(true);
      return;
    }
    track(eventName, { step: 'cancel' });
    onClose();
  };
  const change = (patch) => {
    setDraft(draft.with(patch));
    request.current = null;
    setFailed(false);
  };
  const save = () => {
    if (savingBlocked) return;
    const errors = draft.validate();
    setNameError(errors.name);
    if (errors.name) {
      name.current.focus();
      return;
    }
    if (failed) track(eventName, { step: 'retry' });
    request.current ??= draft.toCreateRequest(tree);
    const result = onCreate(request.current);
    if (result.ok) {
      onClose();
      return;
    }
    track(eventName, { step: 'failed' });
    setFailed(true);
  };
  const dismiss = () => {
    if (discard) return;
    if (pickerOpen) {
      track('roadmap_board_picker', { step: 'cancel', mode });
      closePicker();
      return;
    }
    cancel();
  };
  const onKeyDown = (event) => {
    if (discard) return;
    if (event.key === 'Escape') {
      event.preventDefault();
      event.stopPropagation();
      dismiss();
      return;
    }
    focus(event);
  };
  const pickerView = pickerOpen && (
    <PrerequisitePicker
      choices={choices}
      mode={mode}
      onChoices={setPicker}
      draft={draft}
      layout={pickerLayout}
      headingId={pickerTitleId}
      onCancel={closePicker}
      onApply={(prerequisites) => {
        change({ prerequisites });
        closePicker();
      }}
    />
  );
  const form = (
    <div className="st-board-composer-draft" inert={pickerOpen ? '' : undefined}>
      <header className="st-board-draft-heading">
        {phone && (
          <button className="st-board-draft-cancel" type="button" onClick={cancel}>{COMPOSER.cancel}</button>
        )}
        <h2 id={titleId}>{COMPOSER.title}</h2>
        {phone && <span className="st-board-draft-balance" />}
      </header>
      <form
        className="st-board-composer-form"
        onSubmit={(event) => {
          event.preventDefault();
          save();
        }}
      >
        <div className="st-board-composer-scroll" tabIndex={-1}>
          {nameError && <p className="st-board-draft-name-error" id={errorId}>{nameError}</p>}
          {failed && !savingBlocked && !phone && (
            <div className="st-board-composer-failure" role="alert">
              <AlertCircle size={20} aria-hidden />
              <span>{SAVE_FAILURE.body}</span>
            </div>
          )}
          <label className="st-board-draft-field" htmlFor={nameId}>
            <span>{COMPOSER.name}</span>
            <input
              ref={name}
              id={nameId}
              value={draft.name}
              placeholder={COMPOSER.namePlaceholder}
              autoComplete="off"
              aria-invalid={!!nameError}
              aria-describedby={nameError ? errorId : undefined}
              onChange={(event) => {
                change({ name: event.target.value });
                if (nameError) setNameError(null);
              }}
            />
          </label>
          <label className="st-board-draft-field" htmlFor={descriptionId}>
            <span>{COMPOSER.description}</span>
            <textarea
              id={descriptionId}
              value={draft.description}
              placeholder={COMPOSER.descriptionPlaceholder}
              onChange={(event) => change({ description: event.target.value })}
            />
          </label>
          <div className="st-board-draft-kind">
            <span>{COMPOSER.kind}</span>
            <KindChoice kinds={kinds} value={draft.color} onChoose={(color) => change({ color })} label={COMPOSER.kind} />
          </div>
          <button
            ref={needs}
            type="button"
            className="st-board-draft-needs"
            aria-haspopup="dialog"
            aria-expanded={pickerOpen}
            aria-disabled={tree.nodes.length === 0}
            onClick={() => {
              if (tree.nodes.length === 0) return;
              track('roadmap_board_picker', { step: 'open', mode });
              setPicker(new PrerequisiteChoices(tree, completed, { selected: draft.prerequisites }));
            }}
          >
            <strong>{COMPOSER.prerequisites}</strong>
            <span>{prerequisiteNames(prerequisiteLabels) || COMPOSER.none}</span>
            <ChevronDown size={16} aria-hidden />
          </button>
          {placement.column && (
            <div className="st-board-draft-placement" role="status">
              <strong><PlacementIcon />{COLUMN_TITLES[placement.column]}</strong>
              {placement.body && <span>{placement.body}</span>}
            </div>
          )}
        </div>
        <footer className="st-board-composer-actions">
          {failed && !savingBlocked && phone && <p role="alert">{SAVE_FAILURE.body}</p>}
          <div>
            {failed && !savingBlocked ? (
              <>
                <Button
                  variant={phone ? 'ghost' : 'secondary'}
                  onClick={() => {
                    setFailed(false);
                    request.current = null;
                    name.current.focus();
                  }}
                >
                  {SAVE_FAILURE.keepEditing}
                </Button>
                <Button size={phone ? 'lg' : 'md'} type="submit" disabled={savingBlocked}>{SAVE_FAILURE.retry}</Button>
              </>
            ) : (
              <>
                {!phone && <Button variant="secondary" onClick={cancel}>{COMPOSER.cancel}</Button>}
                <Button size={phone ? 'lg' : 'md'} full={phone} type="submit" disabled={savingBlocked}>{COMPOSER.create}</Button>
              </>
            )}
          </div>
        </footer>
      </form>
    </div>
  );

  return createPortal(
    <div
      ref={layer}
      style={viewport.style}
      className={`st-board-composer-layer ${phone ? 'is-phone' : 'is-wide'}`}
      onKeyDown={onKeyDown}
    >
      {!phone && <div className="st-board-composer-scrim" aria-hidden onClick={dismiss} />}
      <section
        ref={dialog}
        tabIndex={-1}
        role="dialog"
        aria-modal={discard ? undefined : 'true'}
        aria-labelledby={pickerOpen ? pickerTitleId : titleId}
        inert={discard ? '' : undefined}
        className={`st-board-composer ${pickerPage ? 'is-picker-page' : ''}`}
      >
        {pickerPage ? pickerView : <>{form}{pickerView}</>}
      </section>
      {discard && (
        <DiscardDraft
          phone={phone}
          onKeep={() => setDiscard(false)}
          onDiscard={() => {
            track(eventName, { step: 'discard' });
            onClose();
          }}
        />
      )}
    </div>,
    document.body,
  );
}
