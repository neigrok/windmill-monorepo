import { useCallback, useEffect, useMemo, useRef } from 'react';
import { navigate, requestNavigation } from '../../../shell/navigation.js';
import { track } from '../../../telemetry/beacon.js';
import { Board } from '../board/Board.js';
import { t } from '../i18n/index.js';
import { BoundaryFailure } from '../reportFailure.js';

// What the identity row reads and does: Find's handoff, the switcher and the phone's sheet, and the up-next steps Focus ⌄
// lists. `listTrees` reads the account's roadmaps as the device's copy keeps them, each saying its folder, and `openersOf` what
// deleting one takes from the others. The room's verbs are the head's (`useHeadVerbs.js`).
export function useRowVerbs({ treeId, tree, boardTree, shownStats, view, boardQuery, setBoardQuery, progress, revealOnGraph, room: { replicaRef }, listTrees, openersOf }) {
  const { boardActive, switchView } = view;
  const { completed, completedAt } = progress;
  const boardQueryRef = useRef(boardQuery);
  boardQueryRef.current = boardQuery;

  const pageTitle = tree?.title?.trim();
  useEffect(() => {
    document.title = pageTitle ? t('roadmap.room.pageTitle', { title: pageTitle }) : 'Windmill';
    return () => { document.title = 'Windmill'; };
  }, [pageTitle]);

  const onIdentityQuery = useCallback((change) => {
    const query = typeof change === 'function' ? change(boardQueryRef.current) : change;
    const apply = () => { boardQueryRef.current = query; setBoardQuery(query); };
    if (boardActive || !query.searching) { apply(); return; }
    return requestNavigation({ key: 'view:find', run: (tx) => {
      apply();
      switchView('board', { keepFocus: true, transaction: tx });
      track('roadmap_graph_find', { step: 'handoff' });
    } });
  }, [boardActive, switchView, setBoardQuery]);
  const identityFind = useMemo(() => ({ query: boardQuery, onQuery: onIdentityQuery }), [boardQuery, onIdentityQuery]);

  const identityBoard = useMemo(() => {
    if (!boardTree) return null;
    return new Board(boardTree, { completed, completedAt });
  }, [boardTree, completed, completedAt]);
  const upNextColumn = identityBoard?.upNext ?? null;
  const upNext = useMemo(() => upNextColumn
    ? { count: upNextColumn.count, cards: upNextColumn.cards, onOpen: revealOnGraph } : null,
  [upNextColumn, revealOnGraph]);

  const currentRoadmap = useMemo(() => ({
    id: treeId, title: tree?.title, done: shownStats?.done, total: shownStats?.total, dominantKind: shownStats?.dominantKind,
    upNext: identityBoard?.upNext.count, locked: identityBoard?.locked.count,
  }), [treeId, tree?.title, shownStats?.done, shownStats?.total, shownStats?.dominantKind, identityBoard]);
  const identitySheet = useMemo(() => ({
    listTrees, current: currentRoadmap,
    onPickTree: (id, transaction) => transaction ? transaction.navigate(`#/app/${id}`) : navigate(`#/app/${id}`),
    onNewRoadmap: newRoadmap,
    onBrowse: (transaction) => transaction ? transaction.navigate('#/browse') : navigate('#/browse'),
  }), [currentRoadmap, listTrees]);

  const switcher = {
    current: currentRoadmap,
    listTrees,
    openersOf,
    onNew: newRoadmap,
    onPreviewTitle: (id, title) => {
      if (id === treeId) document.title = t('roadmap.room.pageTitle', { title: title.trim() || t('roadmap.common.untitled') });
    },
    // Any row is renamed on the device's copy.
    onRename: async (id, title) => {
      if (!await replicaRef.current.writes.renameRoadmap(id, title)) throw new BoundaryFailure('The name was not written');
    },
    // Any row's deletion is held on the device's copy, and answers itself while held.
    onDelete: (id) => replicaRef.current.writes.deleteRoadmap(id),
  };

  return { switcher, identityFind, upNext, identitySheet };
}

function newRoadmap(transaction) {
  if (transaction?.navigate) return transaction.navigate('#/app/new');
  return navigate('#/app/new');
}
