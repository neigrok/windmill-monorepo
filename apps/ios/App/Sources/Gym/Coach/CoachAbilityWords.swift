import Foundation
import GymDomain

// What Coach did with an ability, in the app's words: a step of What Coach read, and the working line while the answer is on
// its way. The catalog's own phrase is English, for the model; an ability the catalog gains does not build until it has
// words here.
nonisolated extension GymAbilityName {
  var words: LocalizedStringResource {
    switch self {
    case .listRoutines: "Read your program"
    case .listExercises: "Read your movement list"
    case .listSessions: "Read your recent workouts"
    case .getSession: "Read one workout"
    case .getSessions: "Read your workouts"
    case .lastTime: "Read the last time you trained a movement"
    case .getLastTimes: "Read the last time you trained each movement"
    case .getStats: "Read your movement history"
    case .getRecord: LocalizedStringResource("Read a movement's record", comment: "What Coach did: it read the page a movement has, its best and its history")
    case .listNotes: "Read your notes"
    case .listBodyweight: "Read your bodyweight"
    case .getPreferences: "Read your settings"
    case .createRoutine: "Created a routine"
    case .createExercise: "Created a movement"
    case .saveNote: "Saved a note"
    case .shareSession: LocalizedStringResource("Shared a workout", comment: "What Coach did: it made the link that shows a workout to others")
    case .shareLog: LocalizedStringResource("Shared your log", comment: "What Coach did: it made the link that shows the person's training log to others")
    case .proposeRoutineChange: "Wrote a proposal for one of your routines"
    case .proposeRoutineRemoval: "Wrote a proposal to remove a routine"
    case .proposeWorkoutChange: "Wrote a change to this workout"
    case .revokeShare: LocalizedStringResource("Ended a workout link", comment: "What Coach did: the link that showed a workout to others works no more")
    case .startSession: "Started a workout"
    case .logSet: "Logged a set"
    case .logSets: "Logged sets"
    case .importSession: "Added a past workout"
    case .logBodyweight: "Logged a weigh-in"
    case .finishSession: "Finished a workout"
    case .fixSet: LocalizedStringResource("Fixed a set", comment: "What Coach did: it corrected a set already logged")
    case .correctSession: LocalizedStringResource("Corrected a workout", comment: "What Coach did: it corrected a finished workout")
    case .updateExercise: "Updated a movement"
    case .editNote: "Edited a note"
    case .reorderNotes: "Reordered your notes"
    case .setPreferences: "Changed your settings"
    case .deleteSet: "Deleted a set"
    case .discardSession: "Discarded a workout"
    case .deleteNote: "Deleted a note"
    case .deleteBodyweight: "Deleted a weigh-in"
    }
  }
}
