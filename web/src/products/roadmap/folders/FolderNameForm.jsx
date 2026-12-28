import React, { useEffect, useRef, useState } from 'react';
import { Button, Input } from '../../../design-system';
import { t } from '../i18n/index.js';
import { DiscardDraft } from '../step/DiscardDraft.jsx';
import { AdaptiveDialog } from './AdaptiveDialog.jsx';
import { FOLDER_REASONS } from './FolderActs.js';
import './folders.css';

// A folder's name asked for on its own: New folder everywhere, and Rename on a phone. A name another folder holds
// (`holderOf`) is refused as it is typed, and the action waits for a name that is new. `onSave` answers why the name was not
// written, which the form says and stays; null closes it. Leaving a typed name by Escape or the scrim asks first; Cancel
// does not. `opener` is the control it was opened from, as `AdaptiveDialog` reads it.
export function FolderNameForm({ phone, title, action, folder = null, opener = null, holderOf, onSave, onTaken = null, onClose }) {
  const first = folder?.name ?? '';
  const [name, setName] = useState(first);
  const [reason, setReason] = useState(null);
  const [saving, setSaving] = useState(false);
  const [discarding, setDiscarding] = useState(false);
  const form = useRef(null);
  const holder = holderOf(name, folder?.id ?? null);
  const taken = holder !== null;
  const changed = name.trim() !== first.trim();
  const held = saving || taken || !changed || name.trim() === '';

  useEffect(() => {
    if (taken) onTaken?.();
  }, [taken]);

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

  const refusal = taken ? t('roadmap.folder.taken', { folder: holder.name }) : null;
  const trouble = !taken && reason !== null ? FOLDER_REASONS[reason] ?? FOLDER_REASONS.failed : null;
  const actions = <>
    <Button variant="secondary" full={phone} onClick={onClose}>{t('roadmap.common.cancel')}</Button>
    <Button full={phone} held={held} ariaBusy={saving} onClick={save}>{action}</Button>
  </>;

  return (
    <AdaptiveDialog phone={phone} title={title} sheetClass="st-folder-name-sheet" first={form} opener={opener} onClose={leave}
      actions={phone ? <div className="st-folder-sheet-buttons">{actions}</div> : actions}
      instead={discarding ? <DiscardDraft phone={phone} onKeep={() => setDiscarding(false)} onDiscard={onClose} /> : null}>
      <form ref={form} className="st-folder-name-form" onSubmit={save}>
        <Input label={t('roadmap.folder.name')} value={name} maxLength={200} error={refusal} onChange={(event) => {
          setReason(null);
          setName(event.target.value);
        }} />
        <span className="st-board-spoken" role="status">{refusal}</span>
        {trouble && <p className="st-folder-trouble" role="alert">{trouble}</p>}
      </form>
    </AdaptiveDialog>
  );
}
