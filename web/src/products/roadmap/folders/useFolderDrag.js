import { useEffect, useRef, useState } from 'react';

const CARRIED = 'application/x-windmill-roadmap';
const CHIP_CLASS = 'st-folder-chip';

// What a list names a folder's group with, `data-folder`, for a carried roadmap to find it: its id, and nothing for No folder.
export const placeOf = (folder) => folder?.id ?? '';

// A roadmap of a list carried by the pointer to another of its folders, or out to No folder: `row` is what a row that can be
// carried wears, `over` the place under the pointer that would take it, null for none, and `fromFolder` whether the one
// carried now is in a folder, so that a list with no No folder can show one. `onDrop` hears the roadmap and the folder's id,
// null for none. The place it is already in takes nothing, and neither does anything outside the list.
export function useFolderDrag(onDrop) {
  const [carried, setCarried] = useState(null);
  const [over, setOver] = useState(null);
  const drop = useRef(onDrop);
  drop.current = onDrop;

  const end = () => {
    setCarried(null);
    setOver(null);
  };

  useEffect(() => {
    if (carried === null) return undefined;

    const placeUnder = (event) => {
      const place = event.target.closest?.('[data-folder]')?.dataset.folder ?? null;
      return place === placeOf(carried.folder) ? null : place;
    };
    const move = (event) => {
      const place = placeUnder(event);
      setOver(place);
      if (place === null) return;
      event.preventDefault();
      event.dataTransfer.dropEffect = 'move';
    };
    const land = (event) => {
      const place = placeUnder(event);
      end();
      if (place === null) return;
      event.preventDefault();
      drop.current(carried, place === '' ? null : place);
    };

    document.addEventListener('dragenter', move);
    document.addEventListener('dragover', move);
    document.addEventListener('drop', land);
    return () => {
      document.removeEventListener('dragenter', move);
      document.removeEventListener('dragover', move);
      document.removeEventListener('drop', land);
    };
  }, [carried]);

  const row = (roadmap, title) => ({
    draggable: true,
    onDragStart: (event) => {
      event.dataTransfer.setData(CARRIED, roadmap.id);
      event.dataTransfer.effectAllowed = 'move';
      wearChip(event, title);
      // Chromium ends a drag whose start changes the page, so the list answers it a beat later.
      setTimeout(() => setCarried(roadmap));
    },
    onDragEnd: () => setTimeout(end),
  });

  return { carried: carried?.id ?? null, fromFolder: Boolean(carried?.folder), over, row };
}

// The pointer carries the roadmap's name alone, on a small card in the row's own theme, which the browser takes a picture of.
function wearChip({ currentTarget, dataTransfer }, title) {
  const chip = document.createElement('div');
  chip.className = CHIP_CLASS;
  chip.textContent = title;
  (currentTarget.closest('[data-theme]') ?? document.body).append(chip);
  dataTransfer.setDragImage(chip, 16, 18);
  setTimeout(() => chip.remove());
}
