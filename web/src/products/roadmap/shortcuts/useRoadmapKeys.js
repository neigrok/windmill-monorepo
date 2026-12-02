import { useEffect, useRef } from 'react';
import { track } from '../../../telemetry/beacon.js';
import { boardKey, graphOnlyKey } from './shortcutMap.js';

const isField = (element) => element && (element.tagName === 'INPUT' || element.tagName === 'TEXTAREA');
const isTyping = (element) => isField(element) || Boolean(element?.isContentEditable);
const modified = (event) => event.metaKey || event.ctrlKey;

// `room` is the room as it stands: what covers it, what it holds and what it can do.
export function handleRoomKey(event, room) {
  if (event.defaultPrevented) return;
  // Where Coach stands in the room, ⌘K opens it or returns to its field, over a step as over the Board, and under a dialog
  // that is not Coach's own it waits; while Coach covers the room, as a sheet or a page, the room's other keys are its own.
  if (room.coach) {
    if (event.key.toLowerCase() === 'k' && modified(event) && !room.coach.underDialog()) {
      event.preventDefault();
      room.coach.summon('key');
      return;
    }
    if (room.coach.covers) return;
  }
  if (room.canTend) {
    if (event.key === 'Escape' && room.tendOpen) {
      event.preventDefault();
      room.setTendOpen(false);
      return;
    }
    if (!room.covered() && event.key.toLowerCase() === 'k' && modified(event)) {
      event.preventDefault();
      if (!room.tendOpen) track('roadmap_verb', { verb: 'askAI', door: 'key', view: room.boardActive ? 'board' : 'graph', band: room.band });
      room.setTendOpen((open) => !open);
      return;
    }
  }
  if (event.defaultPrevented) return;
  // Whatever covers the room holds the keyboard: under a step open over it, a dialog, the composer or the guide's note
  // being written, no key below reaches the room, wherever focus stands in the cover.
  if (room.covered()) return;
  // Under Coach's Preview the room is a picture of a suggestion: a key that opens or changes a step does nothing.
  if (room.previewing && (['Enter', 'Backspace', 'Delete'].includes(event.key) || (modified(event) && ['z', 'a'].includes(event.key.toLowerCase())))) return;

  const typing = isTyping(document.activeElement);
  if (event.key === 'Enter' && !typing && !event.shiftKey && !event.altKey && !modified(event) && room.activateStep?.(event)) {
    event.preventDefault();
    return;
  }
  const boardAction = boardKey(event, { typing });
  if (boardAction === 'activity') {
    if (!room.activityEnabled) return;
    event.preventDefault();
    room.openActivity('key');
    return;
  }
  if (room.boardActive && graphOnlyKey(event)) {
    if (modified(event) && event.key.toLowerCase() === 'a' && !typing) event.preventDefault();
    return;
  }
  if (room.desktopEditor && modified(event) && event.key.toLowerCase() === 'z') {
    if (typing) return;
    event.preventDefault();
    track('roadmap_board_undo', { act: event.shiftKey ? 'redoKey' : 'undoKey' });
    if (event.shiftKey) room.redo();
    else room.undo();
    return;
  }
  if (room.desktopEditor && modified(event) && event.key.toLowerCase() === 'a') {
    if (typing) return;
    event.preventDefault();
    room.selectEveryStep();
    return;
  }
  if (event.key === 'Escape') {
    room.stepBack();
    return;
  }
  const plainKey = !modified(event) && !event.altKey && !typing;
  if (boardAction === 'find') {
    if (room.focusFind()) event.preventDefault();
    return;
  }
  if (boardAction === 'switch' && room.switchViews) {
    event.preventDefault();
    room.switchViews();
    return;
  }
  if (event.key.toLowerCase() === 'f' && plainKey) {
    event.preventDefault();
    room.focusCamera();
    return;
  }
  if (event.key === '0' && plainKey) {
    event.preventDefault();
    room.showAllSteps();
    return;
  }
  const overlay = { l: 'legend', m: 'minimap' }[event.key.toLowerCase()];
  if (overlay && plainKey) {
    if (room.toggleOverlay(overlay)) event.preventDefault();
    return;
  }
  if (event.key === '?' && !modified(event) && !event.altKey) {
    if (typing) return;
    event.preventDefault();
    room.toggleShortcuts();
    return;
  }
  if (room.desktopEditor && (event.key === 'Backspace' || event.key === 'Delete') && !isField(document.activeElement) && room.deleteSelection()) {
    event.preventDefault();
  }
}

export function handleRoomPaste(event, room) {
  if (!room.desktopEditor || room.covered() || room.coach?.covers || room.previewing || isTyping(document.activeElement)) return;
  const pasted = event.clipboardData?.getData('text/plain') ?? '';
  if (pasted.trim() === '') return;
  event.preventDefault();
  room.openComposer(pasted);
  track('roadmap_board_create', { step: 'open', door: 'paste', view: room.boardActive ? 'board' : 'graph' });
}

// The room's window-level keys: Coach or Ask AI, the editor's chords, the Board's letters and pasted plans.
export function useRoadmapKeys(room) {
  const latest = useRef(room);
  latest.current = room;
  useEffect(() => {
    const onKey = (event) => handleRoomKey(event, latest.current);
    const onPaste = (event) => handleRoomPaste(event, latest.current);
    window.addEventListener('keydown', onKey);
    window.addEventListener('paste', onPaste, true);
    return () => {
      window.removeEventListener('keydown', onKey);
      window.removeEventListener('paste', onPaste, true);
    };
  }, []);
}
