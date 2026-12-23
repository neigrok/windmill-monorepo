import struct Agent.AiFailure
import Foundation
import Sentry
import JournalDomain
import RoadmapSchema
import SyncCore
import SyncEngine
import SyncIOS
import SyncReplica
import SyncSchema
import Synchronization
import WindmillPlatform

nonisolated struct TelemetryMetadata: Sendable {
  let version: String
  let build: String
  let release: String
  let environment: String

  init(info: [String: Any]) {
    func label(_ key: String, fallback: String) -> String {
      guard let value = info[key] as? String, !value.isEmpty, value.count <= 96,
            value.allSatisfy({ $0.isASCII && ($0.isLetter || $0.isNumber || "._-".contains($0)) }) else { return fallback }
      return value
    }
    version = label("CFBundleShortVersionString", fallback: "0")
    build = label("CFBundleVersion", fallback: "0")
    release = "ios-\(version)-\(label("WMSourceRevision", fallback: "local"))"
    let configured = label("WMTelemetryEnvironment", fallback: "development")
    environment = ["production", "development", "test"].contains(configured) ? configured : "development"
  }

  var properties: [String: EventValue] {
    ["platform": .label("ios"), "version": .label(version), "build": .label(build),
     "release": .label(release), "environment": .label(environment)]
  }
}

// The room's telemetry port under a name of its own, for the files that also see the Coach engine's `Telemetry`.
typealias EventTelemetry = Telemetry

nonisolated enum TelemetryPrivacy {
  static let events: Set<String> = [
    "app_started", "app_foregrounded", "app_backgrounded", "auth_restore", "auth_code_requested",
    "auth_code_sent", "auth_sign_in_started", "auth_signed_in", "auth_signed_out",
    "first_run_screen_viewed", "first_run_choice",
    "journal_line_saved", "journal_save_refused", "journal_echo_shown", "journal_echo_opened", "journal_echo_dismissed", "journal_echo_useful",
    "journal_echo_ink", "journal_echo_reader_opened", "journal_page_menu",
    "sync_pull_outcome", "sync_push_outcome", "sync_inverse", "sync_commit", "api_request_failed", "client_error",
    "onboarding_screen_viewed", "onboarding_skipped", "onboarding_finished", "onboarding_interrupted", "onboarding_replayed", "room_switched", "room_adoption_answered", "gym_screen_viewed", "gym_action",
    "gym_activity_set_logged", "gym_activity_offer_refused", "gym_session_started", "gym_session_finished", "gym_set_logged", "gym_routine_saved",
    "gym_workout_adjusted", "gym_exercise_updated", "gym_setup_step", "gym_ask_started", "gym_ask_outcome", "coach_turn", "coach_ability", "gym_proposal_outcome", "gym_connect_tool", "gym_import_recovery",
    "gym_workout_picker", "gym_rest_target_reached", "gym_workout_plan_changed", "gym_receipt_plan_saved", "gym_workout_load_typed",
    "gym_moment_opened", "gym_hidden_workout", "client_update_required", "appearance_chosen",
    "gym_intent_opened", "quick_action", "app_url_refused", "sign_in_restore", "account_delete", "roadmap_room_opened",
    "roadmap_board_complete", "roadmap_board_delete", "roadmap_board_undo", "roadmap_write_refused",
    "roadmap_board_step_open", "roadmap_board_step_action", "roadmap_sheet", "birth", "roadmap_board_create", "roadmap_deletion",
    "roadmap_step_edit", "roadmap_board_edit", "roadmap_view_switch", "roadmap_graph_select", "roadmap_whats_next", "roadmap_graph_fit",
    "roadmap_board_workspace", "roadmap_board_menu", "roadmap_board_sort", "roadmap_board_filter", "roadmap_board_clear",
    "roadmap_board_branch", "roadmap_board_search", "roadmap_board_select", "roadmap_board_bulk", "roadmap_kinds", "roadmap_activity",
    "roadmap_first_read", "roadmap_guide", "roadmap_link_opened", "roadmap_cover", "fork_attempt", "fork_claim",
    "roadmap_tree_open", "roadmap_tree_back", "roadmap_subtree_open", "roadmap_subtree_back", "roadmap_tree_attach",
    "roadmap_landing", "roadmap_write_cannot_land", "roadmap_kept", "roadmap_verb", "roadmap_export",
    "roadmap_coach_opened", "roadmap_coach_ask_refused", "roadmap_coach_turn", "roadmap_coach_ability", "roadmap_coach_stopped", "roadmap_coach_write_undone",
    "roadmap_coach_picture_added", "roadmap_coach_picture_failed", "roadmap_coach_picture_removed", "roadmap_proposal_review_opened",
    "roadmap_coach_draft",
    "roadmap_proposal_decided", "roadmap_proposal_undone",
    "journal_talk_refused", "journal_talk_started", "journal_talk_ended", "journal_talk_undone", "journal_talk_band", "journal_talk_recovered",
    "journal_talk_recovery_waiting", "journal_talk_cancelled",
    "subscription_buy_shown", "subscription_purchase_started", "subscription_purchase_completed", "subscription_purchase_cancelled",
    "subscription_purchase_failed", "subscription_claim_accepted", "subscription_claim_refused", "subscription_claim_retry",
    "subscription_restore_started", "subscription_restore_completed", "subscription_manage_opened",
    "ai_consent_shown", "ai_consent_answered", "ai_consent_changed", "ai_consent_dropped"
  ]
  static let labels: [String: Set<String>] = [
    "room": ["journal", "gym", "roadmap"],
    "page": ["windmill", "roadmap", "journal", "gym"],
    "presentation": ["first_launch", "replay"],
    "screen": ["routine", "routine_editor", "edit_sets", "routine_movement_editor", "receipt", "routine_targets", "routine_movement", "movement", "session", "fix_set", "record", "bodyweight", "weigh_in", "session_share", "history", "notes", "note", "review", "connected_log", "connected_log_guide", "sources", "gym", "routines", "log", "on_this_phone", "coach", "workout", "welcome", "journal", "ink_notes", "keep", "address", "code", "you", "account", "adoption", "discard_adoption", "23a", "23b", "23c", "24c", "24d", "apple_no_account", "apple_expired", "auth_pending", "room_sign_in"],
    "field": ["weight", "reps"],
    "action": ["rename", "equipment", "drafts_rejected", "save_routines", "sign_in", "shown", "screenshot", "describe", "goal", "just_log", "build_manually", "open_routine", "routines_saved", "keep_routines", "photo_selected", "photo_removed", "create", "update", "share", "apply", "reject", "open_gym", "open_journal", "open_roadmap", "dismiss_ink", "write", "done_writing", "keep", "close", "email", "back", "change_email", "resend", "add", "discard", "cancel", "sign_out", "use_account", "create_account", "remove_apple", "retry", "inspect", "fix", "open", "connect", "manage", "hide", "select", "menu", "stage", "new_chat", "view_answer", "open_conversation", "delete_conversation", "retarget", "add_set", "remove_set", "swap", "add_movement", "remove_movement", "rest", "land", "complete", "reset", "delete", "editNote",
               "subtaskAdd", "subtaskToggle", "subtaskDelete", "linkOpen", "linkCancel", "linkAdd", "linkDelete", "noteSave", "undo",
               "openInGraph", "viewBranch", "clear", "copyLink"],
    "outcome": ["empty", "signed_out", "unauthenticated", "busy", "answered", "capped", "fresh", "absent", "offline", "stalled", "decided", "refused", "ok", "completed", "failed", "cancelled", "signed_in", "paused", "anonymous", "linked", "started", "saved", "not-offered", "seat-required", "invalid-input", "invalid-arguments", "load-floor", "load-bound", "result-too-large", "coach-turn-volume", "pending", "unavailable", "settled", "released", "adopted", "read", "left", "cleared", "own", "readable", "unreadable", "copied", "roadmap-unavailable", "unknown-roadmap", "overtaken", "roadmap-not-ready", "not-owner", "out-of-scope", "over-limit", "unknown-step", "closes-cycle", "takes-every-start", "unknown-kind", "address-not-allowed", "opens-roadmap", "step-locked", "hue-taken", "roadmap-changed", "no-change", "no-draft", "product-refused", "stopped", "one-proposal", "one-note", "unknown", "undone", "skipped", "copy_behind",
                // What an Undo of Talk's take came to: its passage removed, the page changed elsewhere, or the store not taking it.
                "removed", "page_changed", "not_saved",
                // A restore whose purchase the service took that turns on no Windmill One for the account.
                "not_entitled"],
    "reason": ["invalid", "too_large", "claim_conflict", "session-open", "session-overlap", "id-taken", "bad-instant", "too-many-sets", "invalid-set", "unknown-exercise", "session-finished", "unsent", "other", "last_root", "closed", "forked", "copy_late", "replaced", "refused", "device", "account-changed", "empty", "denied", "roadmapDeleted", "capFilled", "accessEnded", "noteTooLong", "offline", "allowanceUsed", "capacityUsed", "busy", "signIn", "update", "switchedOff", "didNotAnswer", "unloaded", "unsupported",
               // A save of Talk's that its digest guards, which found the page changed between its read and its save.
               "page_changed",
               // Why Talk could not start (journal-talk.md §4), beside offline, allowanceUsed and busy above.
               "signedOut", "updateRequired", "noWindmillOne", "notFunded", "microphone", "anotherRequest", "off", "defect", "notTurnedOn",
               // Why a take's mark stands unrecovered: the journal's scope not yet pulled whole, or no session the server takes.
               "scope", "session",
               "storekit", "unverified"],
    "store": ["app_store", "play_store", "paddle"],
    // Whether Talk was refused at the press or once a take had opened.
    "phase": Set(TalkRefusal.Phase.allCases.map(\.rawValue)),
    // How a take of Talk ended, or a recovery of its mark: the logic's causes and a change of seat, the driver's; its length
    // in seconds as a bucket; and what began each of its bridges.
    // A Roadmap Coach turn stopped: by the person's Stop, or by the New step form it was asked from closing. A question Roadmap
    // Coach could not ask for its own wiring: from a composer Coach never opened, or with a profile that cannot be built.
    "cause": Set(TakeEnd.Cause.allCases.map(\.rawValue) + RecoveryEnd.Cause.allCases.map(\.rawValue)
                 + ["seat", "person", "form_closed", "unopened", "profile", "not_turned_on"]),
    // The ask before an AI service is used (ai-consent.md): the feature, the choice that answered it, its new position and where.
    "feature": Set(AiFeature.allCases.map(\.rawValue)),
    "answer": Set(AiAskChoice.allCases.map(\.rawValue)),
    "to": ["on", "off"],
    "where": ["ask", "settings"],
    // Which way the microphone went from a take it ended: taken by something else, or its device gone.
    "microphone": ["taken", "gone"],
    "seconds": Set(TalkDriver.lengths.map(\.label)),
    // How a press of Talk opened, its microphone at the touch or after the check (D-7); its wait from the touch to the first
    // `started` as a bucket; and how it was pressed (D-6).
    "open": ["quick", "slow"],
    "wait": Set(TalkDriver.waits.map(\.label)),
    "pressed": Set(TalkPress.allCases.map(\.rawValue)),
    "bridge_1": TalkDriver.bridgeCauses,
    "bridge_2": TalkDriver.bridgeCauses,
    "bridge_3": TalkDriver.bridgeCauses,
    "cap": ["daily", "ceiling", "allowance"],
    "state": ["shown", "opened", "completed", "declined", "failed", "stopped", "interrupted"],
    "seat": ["anon", "bound"],
    // Roadmap Coach (roadmap-coach.md §13): where a person opened it, whether a turn's answer was cut at its output cap, and
    // the ability an Undo of a direct write took back. Of a fill of the New step form's draft: how many fields a turn changed,
    // and whether Create wrote a draft Coach filled; how it was asked and where a turn was asked are under `via` and `door`.
    "entry": ["foot", "step", "row", "sheet", "form"],
    "fields": ["1", "2", "3", "4", "5", "6"],
    "coached": ["true", "false"],
    "truncated": ["true", "false"],
    "ability": ["set_progress", "update_node", "create_node", "connect"],
    // A proposal decided (§13): the state a person's Apply or Reject, or the review's opening, left it in; and where a photo
    // for Coach came from.
    "decision": ["applied", "rejected", "stale", "replaced"],
    "source": ["library", "camera", "file"],
    "target": ["workout", "routine", "none", "roadmap", "step", "root", "subtree"],
    "name": ["list_routines", "list_exercises", "list_sessions", "get_session", "get_sessions", "last_time", "get_last_times", "get_stats", "get_record", "list_notes", "list_bodyweight", "get_preferences", "create_routine", "create_exercise", "save_note", "share_session", "share_log", "propose_routine_change", "propose_routine_removal", "propose_workout_change", "revoke_share", "true", "false", "get_tree", "get_nodes", "find_nodes", "get_progress", "get_diagnostics", "list_trees", "set_progress", "update_node", "create_node", "connect", "propose_roadmap_change", "draft_step", "unoffered"],
    "code": Set(["already-decided", "gone", "debt_outstanding", "coach-turn-volume", "transport", "decode", "storage", "refusal", "other", "invalid_network", "roadmap-unavailable", "unknown-roadmap", "roadmap-not-ready", "not-owner", "out-of-scope", "over-limit", "unknown-step", "closes-cycle", "takes-every-start", "unknown-kind", "address-not-allowed", "opens-roadmap", "step-locked", "hue-taken", "roadmap-changed", "no-change", "no-draft", "product-refused", "one-proposal", "one-note", "unknown", "not-offered", "invalid-input", "seat-required", "not-writable", "bound_to_another_account", "invalid_transaction", "subscriptions_unavailable", "unauthorized", "timeout", "tls"])
      // The codes the Coach engine ends a turn with.
      .union(AiFailure.codes)
      // A notice's refusal code: the engine's, and each product's its registry declares (roadmap's rails declare the same).
      .union(RefusalCode.engine.map(\.text)).union(SyncSchema.registry.products.flatMap(\.codes).map(\.text))
      // What a roadmap Coach turn's own record refused its write with, where roadmap has a kind for it (`RoadmapRefusal.label`).
      .union(["invalid", "taken", "tooLarge", "full", "roadmapGone", "unreachable", "notARoot", "stepOpensARoadmap", "depthLimit"])
      // The wire codes a Talk refusal names.
      .union(TalkRefusal.codes),
    "surface": ["activity", "control", "shortcut", "document", "board", "history"],
    // The rails whose replica reported (`RailsTelemetry`): absent from the shared replica's reports.
    "rails": [RoadmapSchema.registry.name],
    // Whether a set logged outside the app completed its movement's plan and moved the rack on to the next movement.
    "moved_on": ["true", "false"],
    "intent": ["start_workout", "open_workout"],
    "item": ["write", "start", "open_workout", "weigh_in", "bodyweight", "date", "movement", "targets", "routine"],
    "stage": ["started", "room_opened", "complete"],
    "trigger": ["sync", "sign_in"],
    "door": ["accessory", "row", "tab", "history", "handoff", "new_chat", "workout", "swipe", "menu", "page", "card", "step", "list", "empty", "blank", "foot", "form", "room", "graph", "find", "tool", "bulk", "activity", "link", "import", "file", "paste", "band", "more", "review"],
    // The Roadmap room, in the web's vocabulary: the act a Board event tells of, the step of a delete, of the roadmaps'
    // switcher, of a new roadmap or of the step form, the view a step's delete was made on, the group a step stands in
    // when its page opens or its form makes it, whether a step of another roadmap opens the one deleted, the write a
    // refusal or a failure names, and the refusal's kind. A step's page is the web's document, and its acts are the three
    // actions above. A saved edit says of each part of the step whether it changed: `name` above, and the five below.
    // Of the Graph: the view the switch chose or a roadmap opened on, with the roadmap's size as a bucket where the
    // Graph comes up, *Next*'s menu opened and a step picked from it with the steps Up next as a bucket, Fit shown and
    // left, and under a missed budget which one and the roadmap's size as a bucket.
    // Of a step's workspace: the act, among the actions above in the web's words, and the act its Undo took back.
    // Of the Board's query, its selection and the Kinds sheet: the menu opened, the order chosen, what a Clear cleared and
    // where, the way a selection ended, the edit a kind's change made, and the kinds shown as a bucket under `count`.
    // Of Activity and a step's History: what their read came to as they opened, rows or none, and a fold opened; of the
    // room's first read, its spinner shown and how its wait ended. Of the Guide: whether guides from above apply as it
    // opens, how a draft began, a saved guide's length as a bucket, a draft gone past its limit, a save that wrote over a
    // guide written elsewhere, and why a save was not written: refused by the domain, or failed on the device.
    // Of a plan: New Roadmap's door, a copied plan or a file, as it was read back, cleared or could not be read, and the
    // roadmap made with its steps as a bucket under `count`; Paste Steps read back, added with its steps as a bucket,
    // refused with the domain's refusal, cancelled, undone, or reading nothing for an empty clipboard or a paste not
    // allowed, and Settings opened from that band. Of a step that opens a roadmap: attached, changed or detached, whether
    // the roadmap attached is a top-level one or a subtree under `target`, and the attach list opened, a link pasted into it
    // and a roadmap forked first. Of Journal Talk: a press let go while its check ran.
    "act": ["complete", "reset", "delete", "create", "edit", "subtaskToggle", "subtaskDelete", "linkDelete", "recolor", "removeKind", "guide", "graft",
            "attach", "change", "detach"],
    "step": ["confirm", "cancel", "held", "ask", "undo", "open", "switch", "search", "new", "rename", "saved", "discard", "pick", "close",
             "start", "end", "recolor", "delete", "delete_refused", "kind", "unfold", "shown", "ended", "edit", "save", "tooLong", "conflict",
             "read", "clear", "unread", "settings", "refused", "paste", "fork", "attach", "change", "detach", "copy", "discardAll",
             "publish", "private", "link", "sign_in", "update", "requested", "filled", "undone", "retired",
             "checking"],
    "menu": ["sortFilter"],
    "sort": ["roadmap", "newest", "oldest"],
    "what": ["kinds"],
    "from": ["row", "empty"],
    "via": ["done", "act", "edit", "add", "typed", "suggestion"],
    "read": ["loaded", "empty", "missing", "offline", "seeds", "failed"],
    "above": ["none", "some"],
    "length": ["0", "1-500", "501-2000", "2001-4500", "4501-5000"],
    // A roadmap's link and a shared roadmap's cover: the claimed form the address came in, whether the roadmap it named was
    // the person's own, and Fork's one way on the iPhone, the web's instant one on a roadmap's own screen; a failed fork's
    // request names its door, cover or attach.
    // Share and Export (§7.3, §7.4): the verb Share's steps are told under, each step of the sheet, whether a link handed
    // out opens now or once its change reaches Windmill, and Export's door, the root's title menu or a roadmap gone into's
    // … menu, with whether the file was saved.
    "address": ["share", "app"],
    "mine": ["true", "false"],
    "mode": ["instant", "cover", "attach"],
    "verb": ["share"],
    "sent": ["now", "later"],
    "legend": ["add", "rename", "describe", "recolor", "remove"],
    "count": ["0", "1", "2-5", "6-20", "21+"],
    "view": ["board", "graph"],
    "column": ["locked", "upNext", "done"],
    "openers": ["none", "some", "unknown"],
    "description": ["true", "false"],
    "kind": ["true", "false"],
    "prerequisites": ["true", "false"],
    "opens": ["true", "false"],
    "links": ["true", "false"],
    "roadmap": ["true", "false"],
    // Of a step that opens a roadmap: who went into a subtree, and whether a Done mark was set aside or came back.
    "role": ["owner", "reader"],
    "mark": ["kept", "none"],
    "budget": ["first_frame", "frames"],
    // Of a pull that failed: the transaction it failed in, and the part a short read lacked (docs/IOS_OBSERVABILITY.md).
    "pull_step": ["page_chunk", "page_pack", "frame", "settle"],
    "unloaded_part": ["rows", "spent_ids", "entries", "notices", "journal"],
    // What the room tells once of a change that met one made elsewhere (§6): the rule that told it, a step that now
    // follows something else or one brought back, and where it was told, the band or the step's page. The reason a change
    // set aside could not land is under `reason` above, a Copy that reached the pasteboard under `outcome`, and the code
    // of a notice no rule lists under `code`.
    "rule": ["follows", "cameBack"],
    "place": ["band", "step"],
    "steps": ["1-100", "101-1000", "1001-5000", "5001-10000"],
    "write": ["mark", "DeleteNode", "undo", "release", "createRoadmap", "title", "deleteRoadmap", "CreateNode", "EditNode", "workspace", "note",
              "BulkRecolor", "BulkDelete", "AddKind", "RenameKind", "DescribeKind", "RecolorKind", "RemoveKind", "guide", "ImportSubgraph", "pointer", "clearLanding", "dismissNotice",
              "visibility", "coachUndo", "coachDelete"],
    "refusal": ["invalid", "gone", "taken", "tooLarge", "full", "roadmapGone", "unreachable", "notARoot", "stepOpensARoadmap", "depthLimit", "other", "startingStep", "noName", "loop"],
    "appearance": ["light", "dark", "system"],
    "method": ["GET", "POST", "PUT", "DELETE", "email", "apple"],
    "day_kind": ["today"],
    "scope_kind": ["product", "tree", "overlay", "unknown"],
    // A failure of Talk's microphone capture in the system's audio: its error as one word, and the step it met.
    "audio_error": Set(AudioError.allCases.map(\.rawValue)),
    "audio_step": Set(CaptureFailure.Step.allCases.map(\.rawValue)),
    // A file New Roadmap could not read, or Export could not write: its error's domain, and its code as a bucket.
    "error_domain": ["cocoa", "posix", "other"],
    "error_code": ["missing", "permission", "space", "unreadable", "cancelled", "other"],
    // Why an Undo of an act skipped operations when it settled (`sync_inverse`): the engine's closed list, never a code
    // beyond it.
    "skip_reason": Set(InverseSkipReason.allCases.map(\.rawValue)),
    "route": ["/v1/ai", "/v1/auth", "/v1/me", "/v1/sync", "/v1/events", "/v1/gym", "/v1/journal", "/v1/trees", "/v1/subscription",
              "/v1/allowance", "/v1/calls"],
    "failure_kind": Set(["offline", "timeout", "transport", "http", "decode", "encode", "storage", "unloaded", "refusal", "keychain", "flush", "unexpected", "admission", "digest_reset", "doubt_exhausted", "overflow", "rejected", "tls", "sqlite", "digest_mismatch", "malformed", "unexpected_admission", "backoff_exhausted", "fallback", "unsaved", "unseated", "budget", "marks", "host", "wire", "code", "storekit", "unverified",
                         // The AI client's pass door: a 5xx no service refusal explains, and credentials this phone could not read.
                         "proxy-5xx", "credentials",
                         // The sync engine's refusal of an orphan, a joined scope's pull, and a workout proposal not reissued.
                         "orphan_origin_gone", "pull_fault", "refused",
                         // Why a hello stopped a store, as engine §2.4 Product rails words it.
                         "composition-missing", "composition-mismatch"])
      // What failed in Talk's microphone capture (`journal-talk-capture`).
      .union(CaptureFailure.Kind.allCases.map(\.rawValue)),
    "operation": ["ai_installation", "gym_coach_turn", "gym_activity_request", "gym_activity_update", "gym_control_update", "gym_read", "gym_action", "gym_flush", "gym_rest", "gym_import_fix", "gym_import_keep", "gym_import_retry", "gym_import_discard", "auth_request_code", "auth_verify_code", "auth_apple", "auth_apple_create", "auth_methods", "auth_apple_remove", "auth_logout", "auth_restore", "app_open", "journal_read", "journal_save", "journal_draft", "journal_delete", "journal_choice", "journal_echoes", "roadmap_read", "roadmap_write", "roadmap_layout", "roadmap_canvas", "roadmap_progress", "roadmap_fork", "roadmap_export", "roadmap_subscribe", "auth_sign_in", "auth_sign_out", "auth_adopt", "account_delete", "telemetry_storage", "telemetry_delivery", "telemetry_overflow", "telemetry_rejected", "sync_hello", "sync_push", "sync_pull", "sync_live", "sync_live_send", "sync_live_receive", "sync_digest", "sync_admission", "sync_doubt", "storage_open", "storage_read", "storage_write", "storage_prepare", "storage_fork_guard", "keychain_read", "keychain_save", "keychain_delete", "keychain_accounts", "roadmap_plant", "roadmap_file", "roadmap_landing", "roadmap_kept", "agent-host", "ai-call", "ai-pass", "roadmap-coach-turn", "roadmap-coach-apply", "journal-talk-capture", "subscription_read", "journal-talk-access", "ai-live",
                  "journal-talk-save", "journal-talk-read", "journal-talk-send", "journal-talk-recover", "journal-talk-hand-back",
                  "subscription.storekit", "subscription.read", "subscription.claim", "gym_reissue_workout_proposal", "roadmap-coach-photo",
                  "roadmap-coach-read", "sync_joined", "sync_kept_work", "sync_refusal", "sync_composition",
                  "ai_services_read", "ai_services_write", "ai_services_store", "ai_consent_answer"],
  ]

  // The counts a Coach turn carries (Coach §10.2), an Undo of an act's operations, requests, wait and the targets a
  // sign-in's Add gave up (`sync_inverse`), a take of Talk's turns, commits, bridges and failed reads of the store, and a
  // recovery's sessions, those that answered with their words, those whose result stood unknown or gone, and its writes
  // of the page: bounded numbers, never a word.
  static let counts: Set<String> = ["rounds", "ability_calls", "refusals", "answer_bytes", "applied", "skipped", "waiting", "age_ms", "given_up",
                                    "turns", "commits", "bridges", "reads_failed", "sessions", "answered", "gone", "written"]

  static func properties(_ input: [String: String], durationMs: Int64? = nil) -> [String: EventValue] {
    var result: [String: EventValue] = [:]
    for (key, value) in input {
      if labels[key]?.contains(value) == true { result[key] = .label(value) }
      if key == "status", let status = Int(value), (100...599).contains(status) { result[key] = .label(String(status)) }
      // The composition a hello named as it stopped a store (`sync_composition`): a composition's name alone, bounded.
      if key == "served", value.utf8.count <= 64, (try? StoreName(rails: value)) != nil { result[key] = .label(value) }
      if counts.contains(key), let count = Int64(value) { result[key] = .number(min(max(0, count), 10_000_000)) }
    }
    if let durationMs { result["duration_ms"] = .number(min(max(0, durationMs), 86_400_000)) }
    return result
  }

  // What the queue keeps of an event, filtered again: its labels, the numbers of its counts, its duration and the build's
  // metadata.
  static func persistedProperties(_ input: [String: EventValue], fallback: TelemetryMetadata) -> [String: EventValue] {
    var labels: [String: String] = [:]
    for (key, value) in input {
      switch value {
      case .label(let label): labels[key] = label
      case .number(let number) where counts.contains(key): labels[key] = String(number)
      case .number: break
      }
    }
    let duration: Int64?
    if case .number(let number) = input["duration_ms"] { duration = number } else { duration = nil }
    var result = properties(labels, durationMs: duration).merging(fallback.properties) { _, new in new }
    for key in ["version", "build", "release"] {
      if let value = labels[key], !value.isEmpty, value.count <= 96,
         value.allSatisfy({ $0.isASCII && ($0.isLetter || $0.isNumber || "._-".contains($0)) }) { result[key] = .label(value) }
    }
    if let environment = labels["environment"], ["production", "development", "test"].contains(environment) { result["environment"] = .label(environment) }
    return result
  }
}

nonisolated enum CrashReports {
  static func options(info: [String: Any], debug: Bool) -> Options? {
    guard !debug || info["WMDebugTelemetry"] as? String == "YES",
          let dsn = info["WMSentryDSN"] as? String,
          let url = URL(string: dsn), ["https", "http"].contains(url.scheme), url.user != nil, url.host != nil else { return nil }
    let metadata = TelemetryMetadata(info: info)
    let options = Options()
    options.dsn = dsn
    guard options.parsedDsn != nil else { return nil }
    options.releaseName = metadata.release
    options.dist = metadata.build
    options.environment = metadata.environment
    options.sendDefaultPii = false
    options.enableMemoryIntrospection = false
    options.attachScreenshot = false
    options.attachViewHierarchy = false
    options.enableAutoBreadcrumbTracking = false
    options.enableNetworkBreadcrumbs = false
    options.enableNetworkTracking = false
    options.enableCaptureFailedRequests = false
    options.enableSwizzling = false
    options.enableAutoPerformanceTracing = false
    options.enableUIViewControllerTracing = false
    options.enableUserInteractionTracing = false
    options.enableFileIOTracing = false
    options.enableCoreDataTracing = false
    options.enableDataSwizzling = false
    options.enableFileManagerSwizzling = false
    options.enableMetricKit = false
    // App Hangs stay on: a main thread blocked for 2 seconds is the one report of a freeze.
    options.appHangTimeoutInterval = 2
    options.enableStandaloneAppStartTracing = false
    options.enablePersistingTracesWhenCrashing = false
    options.enablePropagateTraceparent = false
    options.configureProfiling = { profile in profile.sessionSampleRate = 0; profile.profileAppStarts = false }
    options.enableAutoSessionTracking = false
    options.enableLogs = false
    options.enableMetrics = false
    options.tracesSampleRate = 0
    options.sessionReplay.sessionSampleRate = 0
    options.sessionReplay.onErrorSampleRate = 0
    options.beforeBreadcrumb = { _ in nil }
    options.beforeSend = scrub
    return options
  }

  static func scrub(_ event: Event) -> Event? {
    event.serverName = nil; event.transaction = nil; event.fingerprint = nil
    event.message = nil; event.request = nil; event.breadcrumbs = nil; event.extra = nil; event.user = nil
    event.tags = TelemetryPrivacy.properties(event.tags ?? [:]).compactMapValues {
      if case .label(let label) = $0 { return label }; return nil
    }.merging(["platform": "ios", "app_language": Locale.app.language.languageCode?.identifier ?? "en"]) { _, new in new }
    let duration = event.context?["telemetry"]?["duration_ms"] as? NSNumber
    let contextFields: [String: Set<String>] = [
      "app": ["app_identifier", "app_name", "app_version", "app_build", "app_start_time", "build_type"],
      "device": ["arch", "family", "model", "model_id", "simulator", "memory_size", "free_memory", "usable_memory", "processor_count", "thermal_state", "low_power_mode"],
      "os": ["name", "version", "build", "kernel_version", "rooted"],
      "runtime": ["name", "version"]
    ]
    event.context = event.context?.filter { contextFields[$0.key] != nil }
    for (key, value) in event.context ?? [:] { event.context?[key] = value.filter { contextFields[key]?.contains($0.key) == true } }
    if let duration {
      event.context = (event.context ?? [:]).merging(["telemetry": ["duration_ms": min(max(0, duration.int64Value), 86_400_000)]]) { _, new in new }
    }
    for exception in event.exceptions ?? [] {
      exception.value = nil; exception.mechanism?.desc = nil; exception.mechanism?.data = nil
    }
    return event
  }

  static func failure(_ operation: String, kind: String, properties: [String: String], durationMs: Int64?) {
    let event = Event(level: .error)
    let exception = Exception(value: "", type: "WindmillHandledFailure")
    exception.mechanism = Mechanism(type: "handled")
    exception.mechanism?.handled = true
    event.exceptions = [exception]
    event.tags = properties.merging(["operation": operation, "failure_kind": kind]) { _, new in new }
    if let durationMs { event.context = ["telemetry": ["duration_ms": min(max(0, durationMs), 86_400_000)]] }
    SentrySDK.capture(event: event)
  }

  static func offline(properties: [String: String]) {
    let event = Event(level: .info)
    event.tags = properties.merging(["failure_kind": "offline"]) { _, value in value }
    SentrySDK.capture(event: event)
  }
}

nonisolated final class AppTelemetry: Telemetry, Sendable {
  struct Identity: Sendable { var account: String?; var token: SessionToken? }
  final class Session: Sendable {
    let identity = Mutex(Identity())
    let offline = Mutex(false)
    let sentryOffline = Mutex(false)
  }
  let session = Session()
  let queue: EventQueue?
  let enabled: Bool
  var connectionRequired: Bool { session.offline.withLock { $0 } || session.sentryOffline.withLock { $0 } }

  init(info: [String: Any], baseURL: URL?, directory: URL, debug: Bool, deliver: EventQueue.Delivery? = nil) {
    enabled = !debug || info["WMDebugTelemetry"] as? String == "YES"
    if let options = CrashReports.options(info: info, debug: debug) { SentrySDK.start(options: options) }
    if enabled, let baseURL {
      let session = self.session
      queue = EventQueue(file: directory.appending(path: "events.json"), baseURL: baseURL,
                         metadata: TelemetryMetadata(info: info), credentials: { session.identity.withLock { $0 } },
                         report: { operation, kind, properties, duration in
                           if ["offline", "timeout"].contains(kind) {
                             let first = session.sentryOffline.withLock { value in let first = !value; value = true; return first }
                             if first { CrashReports.offline(properties: properties.merging(["operation": operation]) { _, value in value }) }
                           } else { CrashReports.failure(operation, kind: kind, properties: properties, durationMs: duration) }
                         }, deliver: deliver)
    } else { queue = nil }
    if let queue {
      Task { [weak queue] in
        while !Task.isCancelled {
          guard let queue else { return }
          await queue.flush()
          try? await Task.sleep(for: .seconds(30))
        }
      }
    }
  }

  func setIdentity(account: String?, token: SessionToken?) {
    session.identity.withLock { $0 = Identity(account: account, token: token) }
    if let queue { Task { await queue.flush() } }
  }

  func event(_ name: String, properties: [String: String], durationMs: Int64?) {
    var properties = properties
    if name == "api_request_failed", ["offline", "timeout"].contains(properties["failure_kind"]) {
      let first = session.offline.withLock { value in
        let first = !value; value = true; return first
      }
      guard first else { return }
      properties["failure_kind"] = "offline"
      let firstSentry = session.sentryOffline.withLock { value in let first = !value; value = true; return first }
      if enabled, firstSentry { CrashReports.offline(properties: properties) }
    } else if ["sync_pull_outcome", "sync_push_outcome", "auth_code_sent", "auth_signed_in"].contains(name), properties["outcome"] == "ok" {
      session.offline.withLock { $0 = false }
      session.sentryOffline.withLock { $0 = false }
    } else if ["sync_pull_outcome", "sync_push_outcome"].contains(name), properties["outcome"] == "failed", connectionRequired {
      return
    }
    guard let queue, TelemetryPrivacy.events.contains(name) else { return }
    let account = session.identity.withLock { $0.account }
    let props = TelemetryPrivacy.properties(properties, durationMs: durationMs)
    Task { await queue.record(name, properties: props, account: account) }
  }

  func failure(_ operation: String, kind: String, properties: [String: String], durationMs: Int64?) {
    if ["offline", "timeout"].contains(kind) {
      event("api_request_failed", properties: properties.merging(["operation": operation, "failure_kind": kind]) { _, value in value }, durationMs: durationMs)
      return
    }
    guard enabled else { return }
    let props = properties.merging(["operation": operation, "failure_kind": kind]) { _, new in new }
    CrashReports.failure(operation, kind: kind, properties: properties, durationMs: durationMs)
    event("client_error", properties: props, durationMs: durationMs)
  }
}

// A rails replica's telemetry: every event and failure its engine, transport, storage and tokens report carries the
// rails' name, so its store's reports stand apart from the shared store's, which go out as they always have.
nonisolated struct RailsTelemetry: Telemetry {
  let sink: any Telemetry
  let rails: String

  func event(_ name: String, properties: [String: String], durationMs: Int64?) {
    sink.event(name, properties: properties.merging(["rails": rails]) { reported, _ in reported }, durationMs: durationMs)
  }

  func failure(_ operation: String, kind: String, properties: [String: String], durationMs: Int64?) {
    sink.failure(operation, kind: kind, properties: properties.merging(["rails": rails]) { reported, _ in reported }, durationMs: durationMs)
  }
}

extension StoreName {
  // The telemetry this store's replica reports through: the shared store's the app's own, a rails store's naming its rails.
  nonisolated func telemetry(_ sink: any Telemetry) -> any Telemetry {
    guard self != .shared else { return sink }
    return RailsTelemetry(sink: sink, rails: description)
  }
}
