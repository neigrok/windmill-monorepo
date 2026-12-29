import React, { useEffect, useId, useRef, useState } from 'react';
import { t } from '../i18n/index.js';
import './folders.css';

// A folder's name written where it stands, from 744px: `folder`'s own rewritten, or with none a new folder's. Enter or a
// press elsewhere saves it, Escape keeps the old one, and so does an empty one, which the head flashes for
// (`onClose({ kept: true })`). A name another folder holds is refused under the field: Enter waits until it differs, and a
// press elsewhere keeps the old one.
export function FolderNameField({ folder = null, holderOf, onSave, onTaken, onClose }) {
  const first = folder?.name ?? '';
  const [name, setName] = useState(first);
  const field = useRef(null);
  const closed = useRef(false);
  const refusalId = useId();
  const holder = holderOf(name, folder?.id ?? null);
  const taken = holder !== null;

  useEffect(() => {
    field.current.focus();
    field.current.select();
  }, []);

  useEffect(() => {
    if (taken) onTaken?.();
  }, [taken]);

  const close = (how) => {
    if (closed.current) return;
    closed.current = true;
    onClose(how);
  };

  const commit = (refocus) => {
    if (closed.current || (taken && refocus)) return;
    const next = name.trim();
    if (!taken && next !== '' && next !== first) onSave(name);
    close({ refocus, kept: next === '' });
  };

  return (
    <span className="st-folder-name-field">
      <input ref={field} value={name} maxLength={200} aria-label={t('roadmap.folder.name')} placeholder={folder ? undefined : t('roadmap.folder.name')} autoComplete="off" spellCheck={false}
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
