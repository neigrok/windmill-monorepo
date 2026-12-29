import React, { useEffect, useRef } from 'react';
import { Circle, Link, Trash2 } from 'lucide-react';
import { Button } from '../../../design-system';
import { formatCount } from '../copy.js';
import { t } from '../i18n/index.js';
import { AdaptiveDialog } from './AdaptiveDialog.jsx';
import { moreOf } from './useLanding.js';
import './folders.css';

const NAMED = 6;

// The question before a folder goes with its roadmaps: which go, with how many roadmaps inside each, the steps elsewhere
// that go with them, and how long an Undo stands. Its words, its count and what it answers with are one value
// (`FolderActs.question`), so its Delete takes the roadmaps it names; it is asked again where the folder holds others while
// it stands. Keep takes the focus, and Escape or the scrim keeps too. On a phone its answers are
// pinned under a list that scrolls.
export function DeleteFolder({ folder, acts, phone, onKeep, onDelete }) {
  const keep = useRef(null);
  const question = acts.question(folder);
  const count = folder.roadmaps.length;
  const shown = formatCount(count);
  const holds = folder.roadmaps.map(({ id }) => id).sort().join(' ');

  useEffect(() => acts.asked(question), [holds]);

  const going = (
    <div className="st-folder-going">
      <p>{t('roadmap.folder.askLead', { count })}</p>
      <ul>
        {folder.roadmaps.slice(0, NAMED).map((roadmap, index) => (
          <li key={roadmap.id}>
            <Circle size={12} aria-hidden />
            <strong>{roadmap.title.trim() || t('roadmap.common.untitled')}</strong>
            {question.inside[index] > 0 && <span>{t('roadmap.folder.askInside', { count: question.inside[index], shown: formatCount(question.inside[index]) })}</span>}
          </li>
        ))}
        {count > NAMED && <li><span>{t('roadmap.folder.askMore', { count: count - NAMED, shown: formatCount(count - NAMED) })}</span></li>}
      </ul>
      {question.cost && <p className="st-folder-cost"><Link size={14} aria-hidden /><span>{costSentence(question.cost)}</span></p>}
      <p>{t('roadmap.folder.askUndo')}</p>
    </div>
  );
  const actions = (
    <div className="st-folder-answers">
      <span ref={keep}>
        <Button variant="secondary" size={phone ? 'lg' : 'md'} full={phone} onClick={() => onKeep(question)}>{t('roadmap.switcher.keep')}</Button>
      </span>
      <span data-answer="delete">
        <Button variant="danger" size={phone ? 'lg' : 'md'} full={phone} onClick={() => onDelete(question)}>{t('roadmap.folder.askDelete', { count, shown })}</Button>
      </span>
    </div>
  );
  const title = <>
    <Trash2 className="st-folder-going-glyph" size={22} strokeWidth={1.67} absoluteStrokeWidth aria-hidden />
    <span>{t('roadmap.folder.askTitle', { folder: folder.name, count, shown })}</span>
  </>;

  return (
    <AdaptiveDialog phone={phone} role="alertdialog" title={title} titleClass="st-folder-going-title" sheetClass="st-folder-delete-sheet" width={480}
      first={keep} opener={moreOf(folder.id)} asked={holds} actions={actions} onClose={() => onKeep(question)}>
      {going}
    </AdaptiveDialog>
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
