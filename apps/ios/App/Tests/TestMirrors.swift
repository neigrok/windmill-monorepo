import Testing
import DomainKit
import SyncEngine
@testable import Windmill

// A failing expectation describes every value it captured, reflecting an object's stored properties all the way down, and
// the app's models reach the whole store: one such failure grew `xcodebuild` past 45 GB. The tests reflect each model as
// its type's name alone, so a failure describes the values it compared.
extension AppRuntime: @retroactive CustomTestReflectable { public nonisolated var customTestMirror: Mirror { Mirror(self, children: [:]) } }
extension SyncEngine: @retroactive CustomTestReflectable { public nonisolated var customTestMirror: Mirror { Mirror(self, children: [:]) } }
extension ActionRunner: @retroactive CustomTestReflectable { public nonisolated var customTestMirror: Mirror { Mirror(self, children: [:]) } }
extension GymModel: @retroactive CustomTestReflectable { public nonisolated var customTestMirror: Mirror { Mirror(self, children: [:]) } }
extension GymCoach: @retroactive CustomTestReflectable { public nonisolated var customTestMirror: Mirror { Mirror(self, children: [:]) } }
extension CoachConversation: @retroactive CustomTestReflectable { public nonisolated var customTestMirror: Mirror { Mirror(self, children: [:]) } }
