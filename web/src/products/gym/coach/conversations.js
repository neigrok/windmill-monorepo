import { Id } from '../../../platform/domain-kit/entities.js';
import { AbilityCall, CoachMessage, CoachThread, Conversation, ReadServed, ReadTally } from '../domain/coach/conversation.js';
import { CoachPictureRow, Mark } from '../domain/coach/turn.js';
import { Proposal, proposalOrReceipt } from '../domain/proposals.js';
import { ProposalDiff } from '../domain/proposalDiff.js';
import { Routine } from '../domain/routines.js';
import { Session, SessionRules, TrainingSet } from '../domain/training.js';
import { WorkoutProposal, WorkoutProposalState } from '../domain/workoutProposals.js';

// What a Coach message made, from the records its calls created: the routines, still standing, with their movements;
// the routine proposals and the workout proposals, this browser's or a phone's, each for its card.
function made(read, message) {
  const created = message.calls.filter((call) => call.isOk).flatMap((call) => call.created);
  const of = (type) => created.filter((ref) => ref.t === type).map((ref) => String(ref.id));
  const routines = read.repository(Routine);
  return {
    routines: of(Routine.type).map((id) => routines.find(new Id(id, Routine), 'drawn'))
      .filter((routine) => routine !== null).map((routine) => ({ id: routine.id.record, name: routine.name, movements: routine.entries.length })),
    proposals: [...new Set(of(Proposal.type))],
    workoutProposals: [...new Set(of(WorkoutProposal.type))],
  };
}

// The receipt a Coach message's calls derive, its own once its writer ended it. When the one workout they read was going on
// as the question was asked, the receipt names it as this workout.
function readOf(read, message) {
  const receipt = message.receipt ?? AbilityCall.receipt(message.calls);
  const tally = receipt?.read;
  if (!tally || typeof tally !== 'object') return null;
  const [workout] = message.calls.filter((call) => call.isOk && call.read instanceof ReadServed).flatMap((call) => call.read.sessions);
  const thisWorkout = tally.sessions === 1 && workout !== undefined && wasOpen(read, workout, message.at);
  return { sets: tally.sets, sessions: tally.sessions, weeks: tally.weeks, thisWorkout };
}

function wasOpen(read, workout, at) {
  const session = read.repository(Session).find(workout, 'drawn');
  if (session === null) return false;
  const { startedAt, finishedAt } = SessionRules.drawn(session, read.repository(TrainingSet).children(workout, 'sessionId', 'drawn'), read.moment.now);
  return startedAt.ms <= at.ms && (finishedAt === null || at.ms <= finishedAt.ms);
}

// Each call the model asked for, in order, as What Coach read draws it: its ability, its outcome, whether it made a record,
// and what it served.
function stepsOf(message) {
  return message.calls.map((call) => ({ name: call.name, ok: call.isOk, made: call.created.length > 0,
    read: call.read instanceof ReadTally ? call.read : call.read.tally, weeks: call.read instanceof ReadTally ? [] : [...call.read.weeks] }));
}

// One conversation as the room draws it: its messages in the order they were said, each Coach message with what it made
// and read, whose turn is running here or elsewhere, and each lifter picture with its copy when this browser keeps one.
export function conversationView(read, threadId, runningHere) {
  const thread = read.repository(CoachThread).find(new Id(threadId, CoachThread), 'drawn');
  if (thread === null) return null;
  const mark = Mark.read(read);
  const messages = new Conversation(read.repository(CoachMessage).children(thread.id, 'threadId', 'drawn')).messages;
  return {
    id: thread.id.record,
    title: thread.title,
    messages: messages.map((message) => {
      if (!message.isCoach) {
        return { id: message.id.record, role: 'lifter', text: message.text, at: message.at.ms,
          pictures: message.pictures.map((picture) => ({ id: picture.id,
            copy: CoachPictureRow.decode(picture.id, read.device(CoachPictureRow.key(picture.id)))?.original ?? null })) };
      }
      const here = runningHere !== null && runningHere.equals(message.id);
      return { id: message.id.record, role: 'coach', text: message.text, at: message.at.ms, state: message.state, truncated: message.truncated,
        answering: message.state !== 'running' ? null : here ? 'here' : 'elsewhere',
        ownMark: mark.names(message.id), read: readOf(read, message), steps: stepsOf(message), ...made(read, message) };
    }),
  };
}

// Whether the conversation `threadId` holds a change to the workout `sessionId` that waits on the person: one a message of
// it made, pending, which the workout can still take: not out of date, and no load under a movement's floor.
export function holdsUndecidedChange(read, threadId, sessionId) {
  const thread = read.repository(CoachThread).find(new Id(threadId, CoachThread), 'drawn');
  if (thread === null || sessionId === null) return false;
  const proposals = read.repository(WorkoutProposal);
  return read.repository(CoachMessage).children(thread.id, 'threadId', 'drawn').filter((message) => message.isCoach)
    .flatMap((message) => made(read, message).workoutProposals)
    .map((id) => proposals.find(new Id(id, WorkoutProposal), 'drawn'))
    .some((proposal) => {
      if (proposal === null || proposal.sessionId.record !== sessionId || proposal.state !== 'pending') return false;
      const state = WorkoutProposalState.of(read, proposal.id);
      return state.outOfDate === null && !state.underFloor;
    });
}

// History, one list with the phones (gym Coach on the AI service §5): every conversation, newest first, with its first
// question as its title and what its last turn made, or the first words of its last answer.
export function historyRows(read) {
  const byThread = new Map();
  for (const message of read.repository(CoachMessage).all('drawn')) {
    const held = byThread.get(message.threadId.record) ?? [];
    held.push(message);
    byThread.set(message.threadId.record, held);
  }
  const routines = read.repository(Routine);
  const workouts = read.repository(WorkoutProposal);
  return read.repository(CoachThread).all('drawn').map((thread) => {
    const messages = new Conversation(byThread.get(thread.id.record) ?? []).messages;
    const last = messages.at(-1);
    const answer = [...messages].reverse().find((message) => message.isCoach) ?? null;
    const making = answer === null ? null : made(read, answer);
    const proposal = making?.proposals.map((id) => proposalOrReceipt(read, new Id(id, Proposal))).find((value) => value) ?? null;
    const routine = proposal === null ? null : routines.find(proposal.routineId, 'drawn');
    const name = proposal?.baseName ?? routine?.name ?? '';
    const workout = making?.workoutProposals.map((id) => workouts.find(new Id(id, WorkoutProposal), 'drawn')).find((value) => value) ?? null;
    return {
      id: thread.id.record,
      title: thread.title,
      at: last?.at.ms ?? 0,
      line: making === null ? null
        : making.routines.length ? { kind: 'created', count: making.routines.length }
          : proposal?.intent === 'remove' ? { kind: 'removal', routine: name }
            : proposal ? { kind: 'proposal', routine: name, count: ProposalDiff.ofRoutine(proposal, routine).blocks.length }
              : workout ? { kind: 'workout', count: workout.countChanges(read.repository(Session).find(workout.sessionId, 'stored')?.plan?.entries ?? []) }
                : answer.text ? { kind: 'words', text: answer.text.split('\n')[0] } : null,
    };
  }).sort((a, b) => b.at - a.at || (a.id < b.id ? 1 : -1));
}
