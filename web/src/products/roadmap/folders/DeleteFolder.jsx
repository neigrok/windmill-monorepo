import React, { useEffect, useId, useRef } from 'react';
import { createPortal } from 'react-dom';
import { Circle, Link, Trash2 } from 'lucide-react';
import { Button, Dialog } from '../../../design-system';
import { Sheet } from '../board/BoardControls.jsx';
import { formatCount } from '../copy.js';
import { t } from '../i18n/index.js';
import './folders.css';

const NAMED = 6;

// The question before a folder goes with its roadmaps: which go, with how many roadmaps inside each, the steps elsewhere
// that go with them, and how long an Undo stands. Keep takes the focus, and Escape or the scrim keeps too. `taking` is
// what the device's copy reads of it (`FolderActs.taking`). A dialog from 744px, a sheet on a phone with its answers
// pinned under a list that scrolls.
export function DeleteFolder({ folder, taking, phone, onKeep, onDelete }) {
  const answers = useRef(null);
  const titleId = useId();
  const count = folder.roadmaps.length;
  const shown = formatCount(count);
  const title = t('roadmap.folder.askTitle', { folder: folder.name, count, shown });

  useEffect(() => {
    answers.current.querySelector('[data-answer="keep"] button').focus();
  }, []);

  const going = (
    <div className="st-folder-going">
      <p>{t('roadmap.folder.askLead', { count })}</p>
      <ul>
        {folder.roadmaps.slice(0, NAMED).map((roadmap, index) => (
          <li key={roadmap.id}>
            <Circle size={12} aria-hidden />
            <strong>{roadmap.title.trim() || t('roadmap.common.untitled')}</strong>
            {taking.inside[index] > 0 && <span>{t('roadmap.folder.askInside', { count: taking.inside[index], shown: formatCount(taking.inside[index]) })}</span>}
          </li>
        ))}
        {count > NAMED && <li><span>{t('roadmap.folder.askMore', { count: count - NAMED, shown: formatCount(count - NAMED) })}</span></li>}
      </ul>
      {taking.cost && <p className="st-folder-cost"><Link size={14} aria-hidden /><span>{costSentence(taking.cost)}</span></p>}
      <p>{t('roadmap.folder.askUndo')}</p>
    </div>
  );
  const buttons = (
    <div ref={answers} className="st-folder-answers">
      <span data-answer="keep"><Button variant="secondary" size={phone ? 'lg' : 'md'} full={phone} onClick={onKeep}>{t('roadmap.switcher.keep')}</Button></span>
      <span data-answer="delete"><Button variant="danger" size={phone ? 'lg' : 'md'} full={phone} onClick={onDelete}>{t('roadmap.folder.askDelete', { count, shown })}</Button></span>
    </div>
  );
  const heading = <><Trash2 className="st-folder-going-glyph" size={22} strokeWidth={1.67} absoluteStrokeWidth aria-hidden /><span>{title}</span></>;

  if (phone) {
    return (
      <Sheet host={document.body} variant="menu" className="st-folder-sheet st-folder-delete-sheet" title={<span className="st-folder-going-title">{heading}</span>} onClose={onKeep}>
        {going}
        {buttons}
      </Sheet>
    );
  }
  return createPortal(
    <Dialog open role="alertdialog" width={480} onClose={onKeep} labelledBy={titleId} footer={buttons}
      header={<h2 id={titleId} className="st-folder-going-title">{heading}</h2>}>
      {going}
    </Dialog>,
    document.body,
  );
}

// The steps elsewhere that go too, the roadmaps they stand in named in bold.
function costSentence({ form, steps: count, tree, first, second, more, trees }) {
  const shown = formatCount(count);
  const named = { tree: <strong>{tree}</strong>, first: <strong>{first}</strong>, second: <strong>{second}</strong> };
  if (form === 'one') return t('roadmap.folder.costOne', { count, shown, tree: named.tree });
  if (form === 'two') return t('roadmap.folder.costTwo', { count, shown, first: named.first, second: named.second });
  if (form === 'more') return t('roadmap.folder.costMore', { count, shown, first: named.first, second: named.second, more });
  return t('roadmap.folder.costUnnamed', { count, shown, trees });
}
