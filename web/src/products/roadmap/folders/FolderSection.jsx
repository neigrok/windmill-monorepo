import React, { useId } from 'react';
import { ChevronDown, ChevronRight, Folder, FolderInput } from 'lucide-react';
import { formatCount } from '../copy.js';
import { t } from '../i18n/index.js';
import './folders.css';

// One folder of the person's roadmaps: its head, which folds and opens the rows, with its count and its `menu`, over the
// rows (`children`) or the words an empty one says. `over` marks it under a roadmap carried to it, and `field` stands in the head's place while the folder is renamed.
export function FolderSection({ folder, folded, flashed, over, phone, field, menu, onFold, onRename, children }) {
  const headId = useId();
  const rowsId = useId();
  const count = folder.roadmaps.length;
  const Chevron = folded ? ChevronRight : ChevronDown;
  return (
    <section className={`st-folder${over ? ' is-over' : ''}`} data-folder={folder.id} aria-labelledby={headId}>
      <div className={`st-folder-head${flashed ? ' st-folder-flash' : ''}`}>
        <h2>
          {field ? <span id={headId} className="st-folder-fold"><Chevron size={16} aria-hidden /><Folder size={16} aria-hidden />{field}</span> : (
            <button id={headId} type="button" className="st-folder-fold" aria-expanded={!folded} aria-controls={rowsId}
              aria-label={t('roadmap.folder.heading', { folder: folder.name, count, shown: formatCount(count) })}
              onClick={(event) => { if (event.detail < 2) onFold(); }}
              onDoubleClick={onRename && (() => {
                onFold();
                onRename();
              })}>
              <Chevron size={16} aria-hidden />
              <Folder size={16} aria-hidden />
              <span className="st-folder-name">{folder.name}</span>
              <span className="st-folder-count">{formatCount(count)}</span>
            </button>
          )}
        </h2>
        {menu}
      </div>
      <div id={rowsId} className={`st-folder-rows${folded ? ' is-folded' : ''}`}>
        <div className="st-folder-clip">
          {count > 0 ? <ul className="st-roadmaps-list">{children}</ul> : (
            <p className="st-folder-empty">
              {phone ? t('roadmap.folder.empty', { icon: <FolderInput size={16} role="img" aria-label={t('roadmap.folder.move')} /> }) : t('roadmap.folder.dropHere')}
            </p>
          )}
        </div>
      </div>
    </section>
  );
}
