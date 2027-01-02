# What lived, hung or was not tried in nine trials, planted into today's code. Each says which test was written or named for it.
# Not here: what no longer has a line of its own, since the line decided nothing and is gone.
from mistakes import Cargo, Gradle, Mistake

JOURNAL_CORE = Cargo("-p device_journal", "packages/device")
APP_CORE = Cargo("-p device_app --lib", "packages/device")
GYM_CORE = Cargo("-p device_gym", "packages/device", minutes=1)
SYNCING = Cargo("-p device_testing --test syncing", "packages/device", minutes=3)

ENGINE = Cargo("-p sync_replica --lib", "packages/sync")
SQLITE = Cargo("-p sync_replica_sqlite", "packages/sync")
REPLICA = Cargo("-p sync_conformance --test replica", "packages/sync", minutes=4)
CORPUS = Cargo("-p sync_conformance --test corpus", "packages/sync", minutes=1)

ROADMAP = Gradle(":roadmap:testDebugUnitTest", minutes=1.5)
COACH = Gradle(":coach:testDebugUnitTest", minutes=0.5)
GYM = Gradle(":gym:testDebugUnitTest", minutes=3)
JOURNAL = Gradle(":journal:testDebugUnitTest", minutes=1)
APP = Gradle(":app:testProbeUnitTest", minutes=4)

TALK = "packages/device/crates/journal/src/talk"
TAKE, TAKES, SESSION = f"{TALK}/take.rs", f"{TALK}/takes.rs", f"{TALK}/session.rs"
DESK, MARK, PASSAGE, RECOVERY = f"{TALK}/desk.rs", f"{TALK}/mark.rs", f"{TALK}/passage.rs", f"{TALK}/recovery.rs"
EDIT = "packages/device/crates/journal/src/edit.rs"
HELD_DAY = "packages/device/crates/journal/src/held.rs"
CHECK = "packages/device/crates/app/src/talk/check.rs"

WORKOUT = "packages/device/crates/gym/src/workout/held_workout.rs"
PICTURE = "packages/device/crates/gym/src/picture.rs"
RECORDS = "packages/device/crates/gym/src/records.rs"

ACCEPTED = "packages/sync/crates/replica/src/sender/accepted_versions.rs"
WRITES = "packages/sync/crates/replica/src/sender/write_map.rs"
CANDIDATES = "packages/sync/crates/replica/src/views/candidates.rs"
UNSENT = "packages/sync/crates/replica/src/queries/unsent_writes.rs"

ROADMAP_ROOM = "apps/android/roadmap/src/main/kotlin/works/windmill/roadmap"
PAGES, FORKS, BOARD = f"{ROADMAP_ROOM}/RoadmapPages.kt", f"{ROADMAP_ROOM}/kept/RoadmapWork.kt", f"{ROADMAP_ROOM}/board/BoardPage.kt"
REVIEW, CARD = f"{ROADMAP_ROOM}/coach/proposal/ReviewPage.kt", f"{ROADMAP_ROOM}/coach/proposal/ProposalCard.kt"
ANSWERED = f"{ROADMAP_ROOM}/coach/ChatReview.kt"
FOOT = "apps/android/coach/src/main/kotlin/works/windmill/coach/CoachFoot.kt"
TALK_WORK = "apps/android/coach/src/main/kotlin/works/windmill/coach/TalkWork.kt"
GYM_ROOM = "apps/android/gym/src/main/kotlin/works/windmill/gym"
LOG, EDITOR = f"{GYM_ROOM}/log/LogRoom.kt", f"{GYM_ROOM}/routines/RoutineEditor.kt"
JOURNAL_ROOM = "apps/android/journal/src/main/kotlin/works/windmill/journal"
HANDS = "apps/android/app/src/main/kotlin/works/windmill/app/talk/JournalTalk.kt"
APPLICATION = "apps/android/app/src/main/kotlin/works/windmill/app/WindmillApplication.kt"
GOOGLE = "apps/android/system/src/main/kotlin/works/windmill/system/CredentialManagerKeys.kt"
MICROPHONE = "apps/android/system/src/main/kotlin/works/windmill/system/PhoneMicrophone.kt"

STORIES = JOURNAL_CORE.only("stories::a_take_goes_as_every_shared_story_says")
FULL_PAGE = JOURNAL_CORE.only("talk::takes::tests::a_full_page_keeps_what_is_saved_and_takes_a_result_that_still_fits")
PRINTED = JOURNAL_CORE.only("stories::no_word_no_level_no_digest_and_no_name_of_a_call_is_printed")
LEGIBLE = JOURNAL_CORE.only("talk::mark::tests::a_row_is_a_mark_only_while_every_part_of_it_is_legible")
SCENES = JOURNAL_CORE.only("held::tests::a_page_is_saved_spoken_on_and_deleted_as_the_shared_cases_say")
JOINED = JOURNAL_CORE.only("held::tests::a_take_expects_its_words_beside_the_refused_ones_they_are_joined_to")
ONE_PRESS = APP_CORE.only("talk::desk::tests::a_press_is_looked_into_once_and_is_over_where_its_person_goes")

BEGUN_LAST = GYM_CORE.only("workout::held_workout::tests::of_two_workouts_that_are_open_a_person_is_in_the_one_begun_last")
IN_ITS_PLACE = GYM_CORE.only("gym::tests::a_set_is_logged_in_the_place_of_one_whose_deletion_may_still_be_undone")
LAST_TIME = GYM_CORE.only("gym::tests::the_last_time_is_told_only_once_the_whole_log_is_here")
FIRST_PICTURE = SYNCING.only("first_picture::the_first_picture_says_nothing_that_the_whole_denies")

GUARD = REPLICA.only("push_answers::a_guard_on_what_a_command_predicted_follows_it_to_the_stamp_its_receipt_says")
GESTURES = REPLICA.only("queue_readers::signed_out_a_record_is_answered_the_gestures_whose_own_deltas_write_it_oldest_first_and_each_once")
VECTORS = CORPUS.only("every_corpus_file_stands_within_its_role_and_every_claimed_vector_passes")

ONE_UNDER_WAY = ROADMAP.only("ReviewTest.while an answer is on its way none other can be given, and what comes of it is told where no review shows it")
LOADS = APP.only("LaunchTest.a room whose store takes long to open shows that it loads, and one that opens at once does not")
LEFT_WHILE_WAITING = APP.only("TalkInAppTest.a press that still waits is lost as its person leaves the app, and nothing listens by itself once they are back")


def in_talk(name: str, file: str, now: str, then: str, named: Cargo = STORIES, harmless: str | None = None) -> Mistake:
    return Mistake(f"pause: {name}", ((file, now, then),), named, (JOURNAL_CORE, SYNCING), harmless)


def in_the_gym(name: str, file: str, now: str, then: str, named: Cargo, harmless: str | None = None) -> Mistake:
    return Mistake(name, ((file, now, then),), named, (GYM_CORE, SYNCING), harmless)


def in_the_engine(name: str, file: str, now: str, then: str, named: Cargo, harmless: str | None = None) -> Mistake:
    return Mistake(name, ((file, now, then),), named, (ENGINE, SQLITE, REPLICA, CORPUS, SYNCING), harmless)


def in_the_roadmap(name: str, file: str, now: str, then: str, named: Gradle) -> Mistake:
    return Mistake(name, ((file, now, then),), named, (ROADMAP,))


def in_coach(name: str, file: str, now: str, then: str, named: Gradle) -> Mistake:
    return Mistake(name, ((file, now, then),), named, (ROADMAP, COACH, GYM))


def in_the_app(name: str, file: str, now: str, then: str, named: Gradle, harmless: str | None = None) -> Mistake:
    return Mistake(name, ((file, now, then),), named, (APP,), harmless)


MISTAKES = [
    in_talk("a full page counts the words it has no room for", SESSION, "SpokenWords::new(self.stored.words.clone(), true)]", "SpokenWords::new(self.stored.words.clone(), false)]", FULL_PAGE),
    in_talk("a full page takes the last turn", TAKE, "true => session.words_on_full_page(),", "true => session.words(),", FULL_PAGE),
    in_talk("last words without room are placed", TAKE, "self.session(call).filter(|_| !has_room)", "self.session(call).filter(|_| !has_room && false)", FULL_PAGE),
    in_talk("a misfit found by an answer keeps its mark", RECOVERY, "        if TakeRecovery::misfits(mark, desk.held().text()) {\n            self.drop_mark(desk);\n            return None;\n        }\n", ""),
    in_talk("a passage read over other words", PASSAGE, "true => rest.is_empty(),", "true => rest.is_empty() || rest.starts_with(' '),"),
    in_talk("a page read whose take wrote nothing and another did", PASSAGE, "false => !Document::is_writing(rest),", "false => true,"),
    in_talk("four bridges", TAKE, "MOST_BRIDGES: usize = 3", "MOST_BRIDGES: usize = 4"),
    in_talk("a take at the last instant of its day", TAKE, "if at >= self.last_end_at()", "if at > self.last_end_at()"),
    in_talk("a check comes to a take that ended", TAKE, "!self.has_sessions() && !self.has_ended()", "!self.has_sessions()"),
    in_talk("a quick take keeps the page of its touch", TAKE, "        self.read_page(desk.held());\n        match self.refusal(at)", "        match self.refusal(at)"),
    # It decided nothing beside the rule that is gone. Now it alone says that only the last call is listened to.
    in_talk("an earlier session is heard", TAKE, "self.sessions.last_mut().filter(|session| session.call() == call)", "self.session(call)"),
    in_talk("a refused bridge leaves its session waiting", TAKE, "            session.give_up();\n        }\n\n        self.blame(EndCause::Bridge, code);", "        }\n\n        self.blame(EndCause::Bridge, code);"),
    in_talk("a loss after the end opens a bridge", TAKE, "        if self.end_sent_at.is_some() {\n            return self.finish(desk);\n        }\n", ""),
    in_talk("a lost session answered with nothing waits on", TAKE, "            session.give_up();\n            session.take_as_heard();\n", "            session.take_as_heard();\n"),
    in_talk("a recovery reads by the mark that was lost", TAKES, "Some(mark) if reading.reads_by(&mark) => reading.read_by(mark),", "Some(mark) if reading.reads_by(&mark) => {}"),
    in_talk("a refused press hides a recovery", TAKES, "        if has_ended && self.shown == Some(Part::Recovery) {\n            return;\n        }\n", ""),
    in_talk("last words are shown settled at once", SESSION, "SpokenWords::new(words.clone(), self.stored.has_last_words)", "SpokenWords::new(words.clone(), true)"),
    in_talk("a turn without a word is counted", SESSION, ".filter(|turn| Document::is_writing(turn.words.as_str())).count()", ".filter(|turn| turn.number > 0).count()"),
    in_talk("a digest is printed", MARK, 'formatter.write_str("PageDigest")', 'write!(formatter, "{:x}", self.0)', PRINTED),
    in_talk("a mark without a session's name", MARK, 'CallId::new(session.get("callId")?.as_str()?)?', 'CallId::new(session.get("callId")?.as_str()?).or(CallId::new("AAAAAAAAAAAAAAAAAAAAAA"))?', LEGIBLE),
    in_talk("spoken words that are gone delete the page", EDIT, "        let is_another_body = typed.document().body() != typed_over.document().body();\n        let has_words", "        let is_another_body = typed != typed_over;\n        let has_words", SCENES),
    in_talk("a save that waits is not joined here", HELD_DAY, "is_kept_by_phone || !self.refused.is_empty()", "is_kept_by_phone", JOINED),
    in_talk(
        "a phone that is left waits for its door", TAKE, "if cause == EndCause::LeftFront && !self.has_started()", "if cause == EndCause::LeftFront && self.captured > 0 && !self.has_started()",
        harmless="where nothing was captured no kept frame holds speech, and the next rule of Take::end ends the take the same way",
    ),
    in_talk(
        "the first of two equal pages is the taken one", DESK, ".rposition(|left| left.holds_same(held))", ".position(|left| left.holds_same(held))",
        harmless="no step makes two saves that leave the same page and mark with a belief between them",
    ),
    Mistake("any plan is heard", ((CHECK, "            && reads.plan == number\n", "            && number != RequestNumber::default()\n"),), ONE_PRESS, (APP_CORE, SYNCING)),
]

MISTAKES += [
    in_the_gym("the workout begun first is the open one", WORKOUT, "open.max_by(", "open.min_by(", BEGUN_LAST),
    in_the_gym("a workout is drawn with sets that were just deleted", WORKOUT, "self.stored.workout().clone(), self.drawn_sets.clone()", "self.stored.workout().clone(), self.stored_sets.clone()", IN_ITS_PLACE),
    in_the_gym("a last time is told while more is still to come", PICTURE, "Some(open) if is_whole => GymPicture::fetch_latest(store, open, &over)?,", "Some(open) if is_whole || !over.is_empty() => GymPicture::fetch_latest(store, open, &over)?,", LAST_TIME),
    in_the_gym(
        "the sets of a workout are read as they were sent", RECORDS, 'ReferringQuery::new(sets, "sessionId", workout, ViewKind::Drawn)?', 'ReferringQuery::new(sets, "sessionId", workout, ViewKind::Stored)?', FIRST_PICTURE,
        harmless="only the first picture asks for them, and it gives way to the whole reading while anything may still be undone",
    ),
]

MISTAKES += [
    in_the_engine("a guard does not follow a stamp that the account moved", ACCEPTED, "names.flat_map(|name| KeySet::touching(handle, name.type_name(), name.id())).collect();", "names.map(|name| KeySet::drawing(handle, name.type_name(), name.id())).collect();", GUARD),
    in_the_engine("whatever is met at a record's key writes that record", UNSENT, "let names_one = written.any(|delta| named.names().contains(delta.name()));", "let names_one = written.next().is_some();", GESTURES),
    in_the_engine("a renamed record keeps its old name where it is only referred to", WRITES, "ranges.extend(KeySet::touching(handle, name.type_name(), name.id()));", "ranges.insert(KeySet::drawing(handle, name.type_name(), name.id()));", VECTORS),
    in_the_engine(
        "a child of another scope is one of this scope's", CANDIDATES, "effects.filter(|(drawn_in, _)| *drawn_in == scope);", "effects.filter(|(drawn_in, _)| *drawn_in == scope || true);", REPLICA,
        harmless="it only loads more: the view folds one scope, and no type with a parent lives in two",
    ),
]

MISTAKES += [
    in_the_roadmap(
        "follow: an end that comes late counts for the next copy", FORKS, "if (fork == asked) fork = Fork(copyId, end)", "fork = Fork(copyId, end)",
        ROADMAP.only("PastedLinkTest.a copy is under way until its own end comes, whatever became of the one that was asked for before it"),
    ),
    in_the_roadmap(
        "sharing: the finished Board offers it for one that a step owns", BOARD, "{ room.work.beginSharing(id) }.takeIf { opened.sharing != null }", "{ room.work.beginSharing(id) }",
        ROADMAP.only("ShareSheetTest.once every step is done the Board itself offers to share, but not one that a step owns"),
    ),
    in_the_roadmap(
        "roadmap-coach: what is known of a chat is overwritten", PAGES, "takeIf { it.about == null && it.talk.conversation == conversation }", "takeIf { it.talk.conversation == conversation }",
        ROADMAP.only("ChatPagesTest.a new chat is about what the one before it was about, and an older one about what that says"),
    ),
    in_the_roadmap("roadmap-coach: it is applied twice at once", REVIEW, "val isFree = acts.underWay == null", "val isFree = true", ONE_UNDER_WAY),
    in_the_roadmap("roadmap-coach: a card is answered while another answer is under way", CARD, "if (acts.isBusy) ButtonState.Disabled else", "if (false) ButtonState.Disabled else", ONE_UNDER_WAY),
    in_the_roadmap("roadmap-coach: an end that no screen shows is told to nobody", ANSWERED, "is ProposalEnd.Refused -> isReviewed", "is ProposalEnd.Refused -> true", ONE_UNDER_WAY),
    in_the_roadmap(
        "roadmap-coach: a rejected card opens", CARD, "if (standing == ProposalStanding.Applied) Modifier.clickable", "if (standing != ProposalStanding.Waiting) Modifier.clickable",
        ROADMAP.only("ReviewTest.a card rejects without a review, and is then a record of what was asked"),
    ),
    in_the_roadmap(
        "roadmap-coach: the new step is not looked for", ANSWERED, "applied.added?.let(::reveal)", "Unit",
        ROADMAP.only("ReviewTest.whoever goes back to the Board finds the first new step there, though it comes after the nearest"),
    ),
    in_coach(
        "roadmap-coach: the keyboard opens again and again", FOOT, "        place.pages.turn { copy(purpose = null) }\n        focus", "        focus",
        ROADMAP.only("CoachTest.the foot leads to the field of a chat about what is open, and Back leads to that again"),
    ),
    in_coach(
        "roadmap-coach: nobody hears of a conversation that began", TALK_WORK, "if (conversation == null && standsIn != null) asked", "if (conversation != null && standsIn != null) asked",
        ROADMAP.only("CoachTest.what one could ask stands over the keyboard, and one tap asks it and opens the conversation that it begins"),
    ),
]

MISTAKES += [
    Mistake(
        "the log's line comes back after it was closed", ((LOG, "        place.pages.knowWait(true)\n", ""),),
        GYM.only("LogTest.a log with nothing in it is called empty only once all of it is here"), (GYM,),
    ),
    Mistake(
        "the name is asked for after it was typed", ((EDITOR, "                        if (it != now.name) asksForName = false\n", ""),),
        GYM.only("GymRoomTest.a new routine without a name is asked for one at Save, and what was built stays"), (GYM,),
    ),
    # The one fault that was found in the code itself, as it was before it was mended.
    Mistake(
        "what Talk writes on the page is told as typed", ((f"{JOURNAL_ROOM}/PageField.kt", "val typed = if (spoken == null) text.toString() else writing.words", "val typed = text.toString()"),),
        JOURNAL.only("TalkTest.the page says what is spoken while nobody types, and TalkBack hears only what stays"), (JOURNAL, APP),
    ),
]

MISTAKES += [
    in_the_app("the gym opens on an empty page", f"{GYM_ROOM}/GymRoom.kt", "Tabs(tabs, chosen, choose, menu) { LoadingPage() }", "Tabs(tabs, chosen, choose, menu)", LOADS),
    in_the_app("the journal opens on an empty page", f"{JOURNAL_ROOM}/JournalRoom.kt", "LoadingPage(Modifier.padding(inside))", "Modifier.padding(inside)", LOADS),
    in_the_app("the roadmaps open on an empty page", f"{ROADMAP_ROOM}/RoadmapRoom.kt", "{ inside -> LoadingPage(Modifier.padding(inside)) }", "{ inside -> Modifier.padding(inside) }", LOADS),
    in_the_app(
        "a press that is owed goes on for nobody", HANDS, "return isOwed && account.whose is Whose.Persons && ", "return isOwed && ",
        APP.only("TalkInAppTest.a press is owed to who was led in once their answers are here, until its room is left or they are signed out"),
    ),
    in_the_app("a press on its way outlives the app", HANDS, "        isOwed = false\n        lastPress += 1\n        keeper.hear", "        isOwed = false\n        keeper.hear", LEFT_WHILE_WAITING),
    in_the_app("a press asks nobody whether the app was left", HANDS, "writing?.handsOver() == true && press == lastPress", "writing?.handsOver() == true", LEFT_WHILE_WAITING),
    in_the_app(
        "a phone without Google's services has a key to forget", GOOGLE, "    } catch (_: ClearCredentialUnsupportedException) {\n        true\n", "    } catch (_: ClearCredentialUnsupportedException) {\n        false\n",
        APP.only("CredentialManagerKeysTest.a phone without a key or without Google's services signs nothing and has nothing to forget"),
    ),
    in_the_app(
        "pause: another microphone goes on", MICROPHONE, "            if (source.isGone(record.routedDevice?.id)) return MicrophoneEnd.Gone\n", "",
        APP.only("PhoneMicrophoneTest.whoever loses the earbuds they spoke into is not heard by the phone"),
    ),
    in_the_app(
        "echo-seat: Talk hears of nobody who left", APPLICATION, "        talk.hear(TalkHeard.Woke)\n", "",
        APP.only("TalkInAppTest.whoever signs out is heard no more, and nothing more of theirs goes out"),
        harmless="it only wakes Talk sooner: what it lets go of goes out with whatever Talk hears next, and that always comes",
    ),
]

MISTAKES = [mistake for mistake in MISTAKES if mistake.name.startswith("echo-seat")]
