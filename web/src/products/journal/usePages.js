import { useEffect, useState, useSyncExternalStore } from 'react';
import { ReplicaChanged } from '../../platform/sync/engine.js';
import { useSyncRecords, useSyncReplica, useSyncSession } from '../../platform/sync/react.js';
import { captureError } from '../../telemetry/sentry.js';
import { pageEditor } from './editor.js';
import { localDay, watchLocalDay } from './localDay.js';
import { emptyPage, journalRoom, pagesOf, readState, retireInvitation, SCOPE, writtenPages } from './pages.js';

// The editor of a page whose engine is not open: nothing is typed.
const NOTHING_TYPED = Object.freeze({ writing: null, failure: null, landed: 0 });
const CLOSED = Object.freeze({ subscribe: () => () => {}, getSnapshot: () => NOTHING_TYPED });

export function useToday() {
  const [today, setToday] = useState(localDay);
  useEffect(() => watchLocalDay(setToday), []);
  return today;
}

// How much of the journal this tab draws from the store (`readState`), told anew as the server answers or stops answering.
export function useReadState() {
  const replica = useSyncReplica('journal');
  const records = useSyncRecords('journal', SCOPE);
  return replica ? readState(replica.engine.getSnapshot(), records) : 'loading';
}

// Today's page and the days before it, from the replica this tab draws (`useSyncReplica`): nothing of another seat's while the
// shell catches up. What the tab has typed and not saved stands over the store's page, whatever room it was typed in and
// whichever seat stands (`PageEditor`).
export function usePages() {
  const journal = useSyncSession('journal');
  const session = useSyncExternalStore(journal.subscribe, journal.getSnapshot, journal.getSnapshot);
  const replica = useSyncReplica('journal');
  const records = useSyncRecords('journal', SCOPE);
  const today = useToday();
  const engine = replica?.engine ?? null;
  const editor = session.engine ? pageEditor(session.engine) : null;
  const { subscribe, getSnapshot } = editor ?? CLOSED;
  const { writing, failure, landed } = useSyncExternalStore(subscribe, getSnapshot, getSnapshot);

  const pages = engine ? pagesOf(engine, records) : [];
  const day = writing?.day ?? today;
  const shown = writing ?? pages.find((page) => page.day === day) ?? emptyPage(day);

  const change = (field, value) => {
    if (engine) editor.change(field, value, shown, replica);
  };
  const retire = (field) => {
    if (engine) retireInvitation(engine, field, replica.binding)
      .catch((error) => { if (!(error instanceof ReplicaChanged)) captureError('journal', 'journal-invitation', error?.stack ?? '', '/journal'); });
  };

  const room = engine ? journalRoom(engine, records) : null;
  const isAnonymous = replica?.state === 'anon';
  const written = writtenPages(pages);
  const { mood, energy, body } = shown.document;
  return { today: day, history: written.filter((each) => each.day < day), loading: !engine,
    firstRun: room?.firstRunKnown && written.length === 0 && room.state.placeholder !== 'retired',
    scalesInvitation: room?.scaleInvitationDue ?? false, retire, settle: async () => (editor ? editor.settle() : true),
    body, mood, energy, landed,
    saveState: saveState({ writing, failure, records, isOnline: session.online, isAnonymous, isPending: Object.values(records.outbox).some((count) => count > 0) }),
    setBody: (value) => change('body', value), setMood: (value) => change('mood', value), setEnergy: (value) => change('energy', value),
  };
}

// Where the words on the screen are, for the note beside the day: why they are not saved, or nothing yet of words on their way.
function saveState({ writing, failure, records, isOnline, isAnonymous, isPending }) {
  if (failure) return failure;
  if (writing) return null;
  if (records.notices.some((notice) => !notice.dismissed)) return 'refused';
  if (!isOnline) return 'offline';
  return isAnonymous || isPending ? 'device' : 'saved';
}
