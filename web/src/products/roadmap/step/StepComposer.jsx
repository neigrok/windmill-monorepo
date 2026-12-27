// New step: the name and the description, and one line that says where the step lands. Its kind and its prerequisites
// stand behind that line, which reads them back closed: the glyph wears the kind, the words count the steps to go.

import React, { useEffect, useId, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { ChevronDown, ChevronUp, Plus, X } from 'lucide-react';
import { Button } from '../../../design-system';
import { track } from '../../../telemetry/beacon.js';
import { kindChoices } from '../model/Legend.js';
import { hueOf } from '../theme.js';
import { PrerequisiteChoices, StepDraft } from './StepDraft.js';
import { PrerequisitePicker } from './PrerequisitePicker.jsx';
import { COLUMN_GLYPHS } from '../board/StepCard.jsx';
import { coverBeneath, useComposerFocus, useComposerViewport } from './composerFocus.js';
import { DiscardDraft } from './DiscardDraft.jsx';
import { COMPOSER, SAVE_FAILURE, newStepLanding, prerequisiteNames, removeChip } from '../copy.js';
import '../board/board.css';
import './composer.css';

export function StepComposer({ tree, completed, legend, band, onCreate, onClose }) {
  const phone = band === 'phone';
  const mode = 'create';
  const eventName = 'roadmap_board_create';
  const viewport = useComposerViewport(phone);
  const [stored, setDraft] = useState(() => new StepDraft());
  const [picker, setPicker] = useState(null);
  const [detailed, setDetailed] = useState(false);
  const [discard, setDiscard] = useState(false);
  const [failed, setFailed] = useState(false);
  const [nameError, setNameError] = useState(null);
  const request = useRef(null);
  const dialog = useRef(null);
  const layer = useRef(null);
  const revalidationReported = useRef(null);
  const name = useRef(null);
  const description = useRef(null);
  const add = useRef(null);
  const returnToAdd = useRef(false);
  const pickerTitleId = useId();
  const errorId = useId();
  const detailsId = useId();
  const choicesId = useId();
  const kindId = useId();
  const prerequisitesId = useId();
  const focus = useComposerFocus(dialog, !discard, { preserveOutsideFocus: true });
  const draft = stored.reconcile(tree);
  const choices = tree.nodes.length > 0 ? picker?.reconcile(tree, completed) ?? null : null;
  const pickerOpen = choices !== null;
  const widePickerLayout = viewport.panelFits ? 'panel' : 'page';
  const pickerLayout = phone ? 'phone' : widePickerLayout;
  const pickerPage = pickerOpen && pickerLayout !== 'panel';
  const placement = draft.placement(tree, completed);
  const landing = newStepLanding(placement);
  const kinds = kindChoices(legend);
  const kind = kinds.find((choice) => choice.hue === draft.color);
  const prerequisites = useMemo(() => draft.prerequisiteRows(tree, completed), [draft, tree, completed]);

  if (draft !== stored) {
    setDraft(draft);
    request.current = null;
    setFailed(false);
  }
  if (choices !== picker) {
    setPicker(choices);
    if (!choices) returnToAdd.current = true;
  }

  useLayoutEffect(() => coverBeneath(layer.current), []);
  useLayoutEffect(() => { name.current.focus({ preventScroll: true }); }, []);

  // The description stands as tall as its words; the dialog's own height stops it, and then it scrolls.
  useLayoutEffect(() => {
    if (!description.current) return;
    description.current.style.height = 'auto';
    description.current.style.height = `${description.current.scrollHeight}px`;
  }, [draft.description, viewport.width, pickerPage]);

  const revalidation = choices?.revalidated.map((row) => row.id).join(',') || null;
  useEffect(() => {
    if (revalidation && revalidation !== revalidationReported.current) {
      track('roadmap_board_picker', { step: 'revalidated', mode });
    }
    revalidationReported.current = revalidation;
  }, [revalidation, mode]);

  useLayoutEffect(() => {
    if (pickerOpen || !returnToAdd.current) return;
    returnToAdd.current = false;
    add.current?.focus({ preventScroll: true });
  }, [pickerOpen]);

  const closePicker = () => {
    returnToAdd.current = true;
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
      onApply={(chosen) => {
        change({ prerequisites: chosen });
        closePicker();
      }}
    />
  );
  // The row leaves, and the focus goes to the one that takes its place, else to Add.
  const removePrerequisite = (id, row) => {
    change({ prerequisites: draft.prerequisites.filter((prerequisite) => prerequisite !== id) });
    const next = row.nextElementSibling ?? row.previousElementSibling;
    (next?.querySelector('button') ?? add.current).focus({ preventScroll: true });
  };
  const details = detailed && (
    <div className="st-board-draft-details" id={detailsId}>
      <div className="st-board-draft-row st-board-draft-kind">
        <span id={kindId}>{COMPOSER.kind}</span>
        <span className="st-board-draft-kind-value" aria-hidden>
          <i style={{ '--draft-kind': hueOf(draft.color).base }} />
          <span>{kind?.label}</span>
          <ChevronDown size={16} />
        </span>
        <select aria-labelledby={kindId} value={draft.color} onChange={(event) => change({ color: event.target.value })}>
          {kinds.map((choice) => <option key={choice.hue} value={choice.hue}>{choice.label}</option>)}
        </select>
      </div>
      <div className="st-board-draft-row">
        <span id={prerequisitesId}>{COMPOSER.prerequisites}</span>
        <button
          ref={add}
          type="button"
          className="st-board-draft-add"
          aria-describedby={prerequisitesId}
          aria-haspopup="dialog"
          aria-expanded={pickerOpen}
          aria-disabled={tree.nodes.length === 0}
          onClick={() => {
            if (tree.nodes.length === 0) return;
            track('roadmap_board_picker', { step: 'open', mode });
            setPicker(new PrerequisiteChoices(tree, completed, { selected: draft.prerequisites }));
          }}
        >
          <Plus size={16} aria-hidden />
          {COMPOSER.add}
        </button>
      </div>
      {prerequisites.length > 0 && (
        <ul className="st-board-draft-prerequisites" aria-label={COMPOSER.prerequisites}>
          {prerequisites.map((row) => (
            <li key={row.id}>
              <LandingGlyph column={row.column} color={row.color} />
              <span>{row.label}<span className="st-board-spoken"> · {row.state}</span></span>
              <button
                type="button"
                aria-label={removeChip({ label: row.label })}
                onClick={(event) => removePrerequisite(row.id, event.currentTarget.parentElement)}
              >
                <X size={16} aria-hidden />
              </button>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
  const form = (
    <form
      className="st-board-composer-form"
      inert={pickerOpen ? '' : undefined}
      onSubmit={(event) => {
        event.preventDefault();
        save();
      }}
    >
      <div className="st-board-composer-body" tabIndex={-1}>
        <div className="st-board-draft-name">
          <input
            ref={name}
            value={draft.name}
            placeholder={COMPOSER.namePlaceholder}
            autoComplete="off"
            aria-label={COMPOSER.name}
            aria-invalid={!!nameError}
            aria-describedby={nameError ? errorId : undefined}
            onChange={(event) => {
              change({ name: event.target.value });
              if (nameError) setNameError(null);
            }}
          />
          {phone && (
            <button className="st-board-draft-close" type="button" aria-label={COMPOSER.cancel} onClick={cancel}>
              <X size={16} aria-hidden />
            </button>
          )}
        </div>
        {nameError && <p className="st-board-draft-name-error" id={errorId} role="alert">{nameError}</p>}
        <textarea
          ref={description}
          className="st-board-draft-description"
          rows={1}
          value={draft.description}
          placeholder={COMPOSER.descriptionPlaceholder}
          aria-label={COMPOSER.description}
          onChange={(event) => change({ description: event.target.value })}
        />
        <button
          type="button"
          className="st-board-draft-landing"
          aria-expanded={detailed}
          aria-controls={detailed ? detailsId : undefined}
          aria-describedby={detailed ? undefined : choicesId}
          onClick={() => {
            if (!detailed) track(eventName, { step: 'details' });
            setDetailed(!detailed);
          }}
        >
          <LandingGlyph column={placement.column} color={draft.color} />
          <span>{landing}</span>
          {detailed ? <ChevronUp size={16} aria-hidden /> : <ChevronDown size={16} aria-hidden />}
        </button>
        <span id={choicesId} hidden>{[kind?.label, prerequisiteNames(prerequisites.map((row) => row.label))].filter(Boolean).join(' · ')}</span>
        <p className="st-board-spoken" role="status">{landing}</p>
        {details}
      </div>
      <footer className="st-board-composer-actions">
        {failed && <p role="alert">{SAVE_FAILURE.body}</p>}
        {failed ? (
          <>
            <Button
              variant="secondary"
              size={phone ? 'lg' : 'md'}
              onClick={() => {
                setFailed(false);
                request.current = null;
                name.current.focus();
              }}
            >
              {SAVE_FAILURE.keepEditing}
            </Button>
            <Button size={phone ? 'lg' : 'md'} type="submit">{SAVE_FAILURE.retry}</Button>
          </>
        ) : (
          <>
            {!phone && <Button variant="secondary" onClick={cancel}>{COMPOSER.cancel}</Button>}
            <Button size={phone ? 'lg' : 'md'} type="submit">{COMPOSER.create}</Button>
          </>
        )}
      </footer>
    </form>
  );

  return createPortal(
    <div
      ref={layer}
      style={viewport.style}
      className={`st-board-composer-layer ${phone ? 'is-phone' : 'is-wide'}`}
      onKeyDown={onKeyDown}
    >
      <div className="st-board-composer-scrim" aria-hidden onClick={dismiss} />
      <section
        ref={dialog}
        tabIndex={-1}
        role="dialog"
        aria-modal={discard ? undefined : 'true'}
        aria-label={pickerOpen ? undefined : COMPOSER.title}
        aria-labelledby={pickerOpen ? pickerTitleId : undefined}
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

// A step's column as its glyph: the ring in the kind's colour for Up next, the lock and the check as the Board's rows wear them.
function LandingGlyph({ column, color }) {
  const Glyph = COLUMN_GLYPHS[column];
  if (Glyph) return <Glyph className="st-board-draft-glyph" size={16} aria-hidden />;
  return <i className="st-board-draft-ring" style={{ '--draft-kind-ring': hueOf(color).ring }} aria-hidden />;
}
