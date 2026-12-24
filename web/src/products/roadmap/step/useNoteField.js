// A step's private note in its field, on the step's page and in the Graph's dock alike. The field opens on the note as it
// stands, and its save names that note as the one its words were typed over, so words another device wrote meanwhile are
// merged in and never read as deleted. A field left as it was opened has nothing to save, and blanks at the ends are cut.
// Words just saved stand as the note until the device's copy shows one of its own, so a field opened again at once is typed
// over them; a save the copy did not take gives the note back as it was.

import { useEffect, useState } from 'react';

// `save({ opened, text })` writes the note, and answers whether the device's copy took it.
export function useNoteField(note, save) {
  const [source, setSource] = useState(null); // `{ opened, text }` while the field is open
  const [saved, setSaved] = useState(null); // `{ over, text }`, `over` the note the device's copy showed as they were saved
  const shown = saved?.over === note ? saved.text : note;
  useEffect(() => setSaved(null), [note]);

  return {
    note: shown,
    text: source?.text ?? null,
    changed: source !== null && source.text !== source.opened,
    open: () => setSource({ opened: shown, text: shown }),
    write: (text) => setSource((current) => ({ ...current, text })),
    close: () => setSource(null),
    async save() {
      const written = { opened: source.opened, text: source.text.trim() };
      setSaved({ over: note, text: written.text });
      const taken = await save(written);
      if (!taken) setSaved(null);
    },
  };
}
