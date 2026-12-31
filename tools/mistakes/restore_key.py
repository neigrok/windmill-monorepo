from mistakes import Cargo, Mistake

ACCOUNT = Cargo("-p device_account", "packages/device")
SYNCING = Cargo("-p device_testing --test syncing", "packages/device", minutes=3)

KEY = "packages/device/crates/account/src/restore_key.rs"
DESK = "packages/device/crates/account/src/account_desk.rs"
PHONE = "packages/device/crates/account/src/phone_file.rs"
APP = "packages/device/crates/app/src/restore_key.rs"

DUTIES = ACCOUNT.only("a_key_opens_only_a_phone_where_no_session_has_been")
REFUSED = ACCOUNT.only("a_key_that_the_service_refuses_is_over_and_any_other_is_tried_again")
NOTED = ACCOUNT.only("what_is_noted_of_a_key_outlives_the_process_and_names_nobody_who_left")
MAKING = SYNCING.only("a_phone_that_dies_while_it_makes_a_key_makes_another_until_the_service_keeps_one")
LATE = SYNCING.only("an_answer_that_is_late_or_turns_the_key_away_notes_none")
LOST = SYNCING.only("a_lost_phone_whose_session_was_ended_never_lets_itself_in_again")
COMING_IN = SYNCING.only("a_new_phone_that_dies_on_its_way_in_comes_in_at_its_next_start")
BY_HAND = SYNCING.only("whoever_signed_in_by_hand_first_stays_and_the_session_of_the_key_is_ended")

OPENS = "(Some(account), KeyNote::CameAlong) => KeyDuty::Opens(account.clone()),"
SAME_KEY = "if phone.key_note()? == KeyNote::Begun(self.challenge.clone()) {"
SIGNS = """            stores.phone().forget_closed_until()?;
            stores.phone().keep_key_note(&KeyNote::Loose)?;
"""


def planted(name, file, now, then, named):
    return Mistake(name, ((file, now, then),), named, (ACCOUNT, SYNCING))


MISTAKES = [
    # What the note leads to.
    planted("a key that is kept for another account rests", KEY, "if has_session && kept == account => {", "if has_session && !kept.as_str().is_empty() => {", DUTIES),
    planted("a phone without a session opens by a loose key", KEY, OPENS, "(Some(account), KeyNote::CameAlong | KeyNote::Loose) => KeyDuty::Opens(account.clone()),", LOST),
    planted("a phone without a session opens by the key it kept", KEY, OPENS, "(Some(account), KeyNote::CameAlong | KeyNote::Kept(_)) => KeyDuty::Opens(account.clone()),", DUTIES),
    planted("a key that came along opens beside a session", KEY, "(Some(account), _) if has_session => KeyDuty::Makes(account.clone()),", "(Some(account), KeyNote::Nothing | KeyNote::Loose | KeyNote::Begun(_) | KeyNote::Kept(_)) if has_session => KeyDuty::Makes(account.clone()),", DUTIES),
    planted("a copy may come in by a loose key", KEY, "KeyNote::Loose | KeyNote::Begun(_) => KeyNote::Loose,", "KeyNote::Loose | KeyNote::Begun(_) => KeyNote::CameAlong,", LOST),
    planted("a copy of a phone that never came in cannot", KEY, "            KeyNote::CameAlong | KeyNote::Kept(_) => KeyNote::CameAlong,\n            KeyNote::Loose |", "            KeyNote::Kept(_) => KeyNote::CameAlong,\n            KeyNote::CameAlong | KeyNote::Loose |", DUTIES),
    planted("a note that nobody can read is none", KEY, "read().unwrap_or(KeyNote::Loose)", "read().unwrap_or(KeyNote::Nothing)", NOTED),
    # The making.
    planted("a late answer notes the key that was begun since", KEY, SAME_KEY, "if let KeyNote::Begun(_) = phone.key_note()? {", LATE),
    planted("a late answer notes a key over whatever stands there", KEY, SAME_KEY, "if !self.challenge.as_str().is_empty() {", LATE),
    planted("a key that was turned away is noted as kept", KEY, "if answer.status() != Some(204) {", "if answer.status().is_none() {", LATE),
    planted("a key is begun without a note", DESK, "                stores.phone().keep_key_note(&KeyNote::Begun(challenge.clone()))?;\n", "", MAKING),
    # The door.
    planted("a challenge that ran out is asked for without end", KEY, "is_spent && !mem::replace(&mut self.has_begun_again, true)", "is_spent && !mem::replace(&mut self.has_begun_again, false)", ACCOUNT.only("a_challenge_that_ran_out_is_asked_for_once_more_and_not_twice")),
    planted("somebody else's key goes on to the service", KEY, "Some(true) if is_looking => RestoreStep::AsksChallenge,", "Some(_) if is_looking => RestoreStep::AsksChallenge,", ACCOUNT.only("a_key_of_somebody_else_is_refused_here_and_no_service_is_asked_without_one")),
    planted("the session of somebody else is taken", KEY, "if opened.person.account() != &self.account {", "if opened.person.account().as_str().is_empty() {", REFUSED),
    planted("a refusal is tried again at the next start", KEY, '} else if answer.is_refused(401, "restore-key-refused") {', '} else if answer.is_refused(403, "restore-key-refused") {', REFUSED),
    # The desk.
    planted("the note of the last key outlives a sign-in", DESK, SIGNS, "            stores.phone().forget_closed_until()?;\n", LOST),
    planted("a sign-in forgets that a key is here", DESK, SIGNS, SIGNS.replace("Loose", "Nothing"), LOST),
    planted("a saved session is not taken up", DESK, "            && credentials.contains(account)\n        {\n            self.wish", "            && credentials.is_empty()\n        {\n            self.wish", COMING_IN),
    planted("a session is taken up at every start", DESK, "            && stores.phone().key_note()? == KeyNote::CameAlong\n", "", MAKING),
    planted("a door lets in whoever was quicker by hand", DESK, "if self.key_duty(stores, credentials)? != awaited {", "if self.key_duty(stores, credentials)? != awaited && credentials.len() > 1 {", BY_HAND),
    planted("a refused key still opens the next start", DESK, "                stores.phone().keep_key_note(&KeyNote::Loose)?;\n                Ok(Restored::Nothing)", "                Ok(Restored::Nothing)", SYNCING.only("a_key_that_the_service_refuses_is_tried_once_and_let_go_of")),
    planted("a late letting go strikes out the next key", DESK, "if self.key_duty(stores, credentials)? != KeyDuty::LetsGo {", "if self.key_duty(stores, credentials)? != KeyDuty::LetsGo && credentials.len() > 1 {", LOST),
    planted("a key is asked for while the account changes", DESK, "if self.changes_hands(stores, credentials)? {\n            return Ok(KeyDuty::Rests);", "if self.changes_hands(stores, credentials)? && credentials.len() > 9 {\n            return Ok(KeyDuty::Rests);", SYNCING.only("no_key_is_made_or_tried_while_the_account_changes_and_one_who_left_leaves_none")),
    # The file, and a store that does not say.
    planted("a copy keeps the note of the phone it is of", PHONE, "&PhoneFile::key_note_in(table)?.copied(),", "&PhoneFile::key_note_in(table)?,", ACCOUNT.only("a_file_copied_from_another_phone_keeps_what_its_person_chose_and_drops_what_was_that_phones")),
    planted("whoever leaves takes the note along and the key stays", PHONE, "        forgotten.push(PhoneFile::key_write(&KeyNote::Loose));\n", "", NOTED),
    planted("a session that nobody could ask about is dropped", APP, "restored.unwrap_or_else(|| door.unwanted())", "restored.unwrap_or(Restored::Nothing)", BY_HAND),
]
