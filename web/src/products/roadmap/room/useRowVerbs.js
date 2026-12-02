import { useCallback, useEffect, useMemo, useRef } from 'react';
import { navigate, requestNavigation } from '../../../shell/navigation.js';
import { track } from '../../../telemetry/beacon.js';
import { Board } from '../board/Board.js';
import { t } from '../i18n/index.js';
import { deleteTree, listAllTrees, renameTree } from '../persistence/TreeRegistry.js';
import { BoundaryFailure } from '../reportFailure.js';
import { deleteDeviceTree, deleteLocalTree, readDeviceTrees, renameLocalTree } from '../sync/localTrees.js';
import { withDeviceOpeners } from '../identity/deleteCost.js';

// What the identity row reads and does: Find's handoff, the switcher and the phone's sheet, and the up-next steps Focus ⌄
// lists. `listTrees` reads the account's roadmaps where the room keeps its own list (the replica's); without it the
// switcher and the sheet read the server's and the device's. The room's verbs are the head's (`useHeadVerbs.js`).
export function useRowVerbs({ treeId, tree, boardTree, shownStats, view, boardQuery, setBoardQuery, progress, revealOnGraph, room: { sessionRef, replicaRef }, listTrees = null }) {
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
    listTrees: listTrees ?? listAllTrees, current: currentRoadmap,
    onPickTree: (id, transaction) => transaction ? transaction.navigate(`#/app/${id}`) : navigate(`#/app/${id}`),
    onNewRoadmap: newRoadmap,
    onBrowse: (transaction) => transaction ? transaction.navigate('#/browse') : navigate('#/browse'),
  }), [currentRoadmap, listTrees]);

  const switcher = {
    current: currentRoadmap,
    listTrees: listTrees ?? listSwitcherTrees,
    onNew: newRoadmap,
    onPreviewTitle: (id, title) => {
      if (id === treeId) document.title = t('roadmap.room.pageTitle', { title: title.trim() || t('roadmap.common.untitled') });
    },
    // Where the room reads the device's copy, any row is renamed there. Otherwise a local row renames the blob and device
    // index, and a server row goes through the registry.
    onRename: async (id, title, { local = false } = {}) => {
      const replica = replicaRef.current;
      if (replica) {
        if (!await replica.writes.renameRoadmap(id, title)) throw new BoundaryFailure('The name was not written');
        return undefined;
      }
      if (id === treeId && sessionRef.current?.renameTree(title)) return undefined;
      return local ? renameLocalTree(id, title) : renameTree(id, title);
    },
    // Where the room reads the device's copy, any row's deletion is held there, and answers itself while held. Otherwise the
    // server first, so a refused delete leaves the room live; then the session, or its pagehide flush resurrects the blob.
    // A tree that lives only here goes with the steps of the other trees here that open it, or not at all (deleteDeviceTree).
    onDelete: async (id, { local = false } = {}) => {
      const replica = replicaRef.current;
      if (replica) return replica.writes.deleteRoadmap(id);
      if (local) return deleteDeviceTree(id, { live: sessionRef.current });
      await deleteTree(id);
      if (id === treeId) sessionRef.current?.close();
      return deleteLocalTree(id);
    },
  };

  return { switcher, identityFind, upNext, identitySheet };
}

// The switcher's list, each row of a tree that lives only here with what deleting it takes, as the device counts it. A
// device read that fails, already reported, leaves those rows without it and the confirmation asks its question alone.
async function listSwitcherTrees() {
  const [rows, trees] = await Promise.all([listAllTrees(), readDeviceTrees().catch(() => null)]);
  return trees ? withDeviceOpeners(rows, trees) : rows;
}

function newRoadmap(transaction) {
  if (transaction?.navigate) return transaction.navigate('#/app/new');
  return navigate('#/app/new');
}
