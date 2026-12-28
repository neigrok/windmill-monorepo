import React, { useEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { Button, Dialog, Input } from '../../../design-system';
import { Sheet } from '../board/BoardControls.jsx';
import { t } from '../i18n/index.js';
import { DiscardDraft } from '../step/DiscardDraft.jsx';
import { useComposerViewport } from '../step/composerFocus.js';
import { FOLDER_REASONS } from './FolderActs.js';
import './folders.css';

// A folder's name asked for on its own: New folder everywhere, and Rename on a phone, a dialog from 744px and a sheet over
// the keyboard on a phone. A name another folder holds (`named`) is refused as it is typed, and the action waits for a
// name that is new. `onSave` answers why the name was not written, which the form says and stays; null closes it. Leaving
// a typed name by Escape or the scrim asks first; Cancel does not.
export function FolderNameForm({ phone, title, action, folder = null, named, onSave, onTaken = null, onClose }) {
  const first = folder?.name ?? '';
  const [name, setName] = useState(first);
  const [reason, setReason] = useState(null);
  const [saving, setSaving] = useState(false);
  const [discarding, setDiscarding] = useState(false);
  const form = useRef(null);
  const opener = useRef(document.activeElement);
  const viewport = useComposerViewport(phone);
  const holder = named(name);
  const taken = holder !== null && holder.id !== folder?.id;
  const changed = name.trim() !== first.trim();
  const held = saving || taken || !changed || name.trim() === '';

  useEffect(() => {
    if (discarding) return;
    const field = form.current.querySelector('input');
    field.focus();
    field.select();
  }, [discarding]);

  useEffect(() => {
    if (taken) onTaken?.();
  }, [taken]);

  useEffect(() => () => {
    requestAnimationFrame(() => {
      if (document.activeElement === document.body) opener.current?.focus({ preventScroll: true });
    });
  }, []);

  const leave = () => {
    if (saving) return;
    if (changed) setDiscarding(true);
    else onClose();
  };

  const save = async (event) => {
    event?.preventDefault();
    if (held) return;
    setSaving(true);
    const refused = await onSave(name);
    if (refused === null) return onClose();
    setSaving(false);
    setReason(refused);
  };

  if (discarding) {
    return createPortal(
      <div className={`st-folder-discard${phone ? ' is-phone' : ''}`}>
        <DiscardDraft phone={phone} onKeep={() => setDiscarding(false)} onDiscard={onClose} />
      </div>,
      document.body,
    );
  }

  const refusal = taken ? t('roadmap.folder.taken', { folder: holder.name }) : null;
  const trouble = !taken && reason !== null ? FOLDER_REASONS[reason] ?? FOLDER_REASONS.failed : null;
  const field = (
    <form ref={form} className="st-folder-name-form" onSubmit={save}>
      <Input label={t('roadmap.folder.name')} value={name} maxLength={200} error={refusal} onChange={(event) => {
        setReason(null);
        setName(event.target.value);
      }} />
      <span className="st-board-spoken" role="status">{refusal}</span>
      {trouble && <p className="st-folder-trouble" role="alert">{trouble}</p>}
    </form>
  );
  const buttons = <>
    <Button variant="secondary" full={phone} onClick={onClose}>{t('roadmap.common.cancel')}</Button>
    <Button full={phone} held={held} ariaBusy={saving} onClick={save}>{action}</Button>
  </>;

  if (!phone) return createPortal(<Dialog open onClose={leave} title={title} footer={buttons}>{field}</Dialog>, document.body);
  return (
    <Sheet host={document.body} variant="menu" className="st-folder-sheet st-folder-name-sheet" style={viewport.style} title={title} onClose={leave}>
      {field}
      <div className="st-folder-sheet-buttons">{buttons}</div>
    </Sheet>
  );
}
