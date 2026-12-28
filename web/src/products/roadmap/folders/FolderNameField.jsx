import React, { useEffect, useId, useRef, useState } from 'react';
import { t } from '../i18n/index.js';
import './folders.css';

// A folder's name rewritten where it stands, from 744px. Enter or a press elsewhere saves it, Escape keeps the old one, and
// so does an empty one, which the head flashes for (`onClose({ kept: true })`). A name another folder holds is refused
// under the field: Enter waits until it differs, and a press elsewhere keeps the old one.
export function FolderNameField({ folder, named, onSave, onTaken, onClose }) {
  const [name, setName] = useState(folder.name);
  const field = useRef(null);
  const closed = useRef(false);
  const refusalId = useId();
  const holder = named(name);
  const taken = holder !== null && holder.id !== folder.id;

  useEffect(() => {
    field.current.focus();
    field.current.select();
  }, []);

  useEffect(() => {
    if (taken) onTaken();
  }, [taken]);

  const close = (how) => {
    if (closed.current) return;
    closed.current = true;
    onClose(how);
  };

  const commit = (refocus) => {
    if (closed.current || (taken && refocus)) return;
    const next = name.trim();
    if (!taken && next !== '' && next !== folder.name) onSave(name);
    close({ refocus, kept: next === '' });
  };

  return (
    <span className="st-folder-name-field">
      <input ref={field} value={name} maxLength={200} aria-label={t('roadmap.folder.name')} autoComplete="off" spellCheck={false}
        aria-invalid={taken ? 'true' : undefined} aria-describedby={taken ? refusalId : undefined}
        onChange={(event) => setName(event.target.value)}
        onBlur={() => commit(false)}
        onKeyDown={(event) => {
          if (event.nativeEvent.isComposing) return;
          if (event.key === 'Enter') {
            event.preventDefault();
            commit(true);
          }
          if (event.key === 'Escape') {
            event.preventDefault();
            event.stopPropagation();
            close({ refocus: true, kept: false });
          }
        }} />
      <span id={refusalId} className="st-folder-name-refusal" role="status">{taken ? t('roadmap.folder.taken', { folder: holder.name }) : ''}</span>
    </span>
  );
}
