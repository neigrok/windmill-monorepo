use std::collections::{BTreeMap, BTreeSet};
use std::fs;

use device_account::account_call::AccountCall;
use device_account::account_desk::Standstill;
use device_account::phone_stores::SignedIn;
use device_account::restore_key::{
    KeyAnswer, KeyMaking, KeyTask, RestoreDoor, RestoreStep, Restored,
};
use device_app::account::Progress;
use device_kit::service_call::ServiceAnswer;
use serde_json::{Value, json};
use sync_core::id::AccountId;
use sync_replica::account_change::change::SignOutAnswer;

use crate::pages::Folder;
use crate::whole_phone::{Reach, Services, WholePhone};

fn john() -> AccountId {
    AccountId::new("John Doe").unwrap()
}

// Google's services on one phone, which hold one key for our app. It outlives the app's processes, and a transfer carries it to the next phone.
#[derive(Clone, Default)]
struct PhoneKeys {
    // Its id, and whose it is by the handle it was made with.
    held: Option<(String, String)>,
}

impl PhoneKeys {
    fn make(&mut self, id: &str, request: &str) -> String {
        let asked: Value = serde_json::from_str(request).unwrap();
        let handle = asked["user"]["id"].as_str().unwrap();

        self.held = Some((id.to_owned(), handle.to_owned()));
        json!({"id": id, "response": {"attestationObject": "o2M"}}).to_string()
    }

    fn sign(&self, request: &str) -> Option<String> {
        let asked: Value = serde_json::from_str(request).unwrap();
        let (id, handle) = self.held.as_ref()?;

        let signed = json!({"clientDataJSON": asked["challenge"], "userHandle": handle});
        Some(json!({"id": id, "response": signed}).to_string())
    }
}

// John's account at its service, as far as it has to do with keys. A key hangs on the session that kept it.
#[derive(Default)]
struct KeyService {
    open: BTreeSet<String>,
    // The session of each key, by the key's id.
    kept: BTreeMap<String, String>,
    challenges: BTreeSet<String>,
    minted: usize,
}

impl KeyService {
    fn mint(&mut self, kind: &str) -> String {
        self.minted += 1;
        format!("{kind}-{}", self.minted)
    }

    fn open_session(&mut self) -> String {
        let token = self.mint("session");
        self.open.insert(token.clone());
        token
    }

    fn opens_by(&self, keys: &PhoneKeys) -> bool {
        let session = keys.held.as_ref().and_then(|(id, _)| self.kept.get(id));

        session.is_some_and(|session| self.open.contains(session))
    }

    fn answer(&mut self, call: &AccountCall, session: Option<&str>) -> (u16, String) {
        let sent = call.request();
        let sent: Value = serde_json::from_str(sent.body().unwrap()).unwrap_or_default();
        let key = sent["answer"]["id"].as_str().unwrap_or_default().to_owned();

        match call {
            AccountCall::KeepRestoreKey(_) => {
                let session = session.unwrap();
                if !self.open.contains(session) {
                    return (401, json!({"code": "unauthenticated"}).to_string());
                }
                self.kept.retain(|_, keeper| keeper != session);
                self.kept.insert(key, session.to_owned());
                (204, String::new())
            }
            AccountCall::MintRestoreChallenge => {
                let challenge = self.mint("challenge");
                self.challenges.insert(challenge.clone());
                (201, json!({"challenge": challenge}).to_string())
            }
            AccountCall::SendRestoreSignature(_) => {
                let challenge = sent["answer"]["response"]["clientDataJSON"].as_str().unwrap();
                if !self.challenges.remove(challenge) {
                    return (
                        410,
                        json!({"code": "restore-challenge-expired"}).to_string(),
                    );
                }
                let is_open = self.kept.get(&key).is_some_and(|keeper| self.open.contains(keeper));
                if !is_open {
                    return (401, json!({"code": "restore-key-refused"}).to_string());
                }

                let user = json!({"id": "John Doe", "name": "John", "email": "john@example.com"});
                let session = self.open_session();
                (200, json!({"user": user, "session": session}).to_string())
            }
            AccountCall::ReadMethods
            | AccountCall::RemoveMethod(_)
            | AccountCall::CloseAccount(_)
            | AccountCall::ReadSubscription
            | AccountCall::MintGoogleNonce
            | AccountCall::SendGoogleStatement(_)
            | AccountCall::SendAppleReturn { .. }
            | AccountCall::CreateAppleAccount(_)
            | AccountCall::ProveAppleAccount { .. }
            | AccountCall::ReportAnswer(_) => panic!("no key is asked about: {call:?}"),
        }
    }
}

// What the phone is to do about its key.
fn task(phone: &WholePhone<'_>) -> &'static str {
    match phone.device.key_task(&phone.credentials).0 {
        Some(KeyTask::Makes(_)) => "makes",
        Some(KeyTask::Opens(_)) => "opens",
        Some(KeyTask::LetsGo) => "lets go",
        None => "rests",
    }
}

fn making(phone: &WholePhone<'_>) -> KeyMaking {
    let Some(KeyTask::Makes(making)) = phone.device.key_task(&phone.credentials).0 else {
        panic!("no key is to be made");
    };
    making
}

fn door(phone: &WholePhone<'_>) -> RestoreDoor {
    let Some(KeyTask::Opens(door)) = phone.device.key_task(&phone.credentials).0 else {
        panic!("no key opens anything here");
    };
    door
}

// Begins a key and does so many steps of it: Google's services make it, the service keeps its half, the phone hears so.
fn make_key(
    phone: &WholePhone<'_>,
    keys: &mut PhoneKeys,
    service: &mut KeyService,
    session: &str,
    steps: usize,
) -> KeyMaking {
    let making = making(phone);
    if steps == 0 {
        return making;
    }

    let made = keys.make(&service.mint("key"), &making.request());
    if steps == 1 {
        return making;
    }

    let call = AccountCall::KeepRestoreKey(KeyAnswer::parse(&made).unwrap());
    let (status, body) = service.answer(&call, Some(session));
    if steps == 2 {
        return making;
    }

    let answer = ServiceAnswer::new(Some((status, body.as_bytes())));
    let (turn, fault) = phone.device.hear_key_kept(&making, answer);
    assert_eq!((turn.reports(), fault), (&[][..], None));
    making
}

// Walks on through the door for so many steps at most.
fn walk(door: &mut RestoreDoor, keys: &PhoneKeys, service: &mut KeyService, steps: usize) {
    for _ in 0..steps {
        let call = match door.step().clone() {
            RestoreStep::LooksForKey { request } | RestoreStep::Signs { request } => {
                let signed = keys.sign(&request);
                door.hear_key(signed.and_then(|signed| KeyAnswer::parse(&signed)));
                continue;
            }
            RestoreStep::AsksChallenge => AccountCall::MintRestoreChallenge,
            RestoreStep::SendsSignature(signed) => AccountCall::SendRestoreSignature(signed),
            RestoreStep::Over(_) => return,
        };

        let (status, body) = service.answer(&call, None);
        door.hear_call(ServiceAnswer::new(Some((status, body.as_bytes()))));
    }
}

// The session that John signs in by.
fn session(phone: &WholePhone<'_>, door: &RestoreDoor) -> String {
    let (restored, turn) = phone.device.end_restore(door, &phone.credentials);
    assert_eq!(turn.reports(), []);
    let Restored::SignsIn(session) = restored else {
        panic!("nobody was let in: {restored:?}");
    };

    assert_eq!(session.person.account(), &john());
    session.credential.as_str().to_owned()
}

fn comes_in(phone: &mut WholePhone<'_>, keys: &PhoneKeys, service: &mut KeyService) -> String {
    let mut door = door(phone);
    walk(&mut door, keys, service, 4);
    let session = session(phone, &door);

    phone.is_let_in = true;
    phone.signs_in("John Doe");
    session
}

// A process of John's phone, whose services take no word from it while it has no session.
fn started<'s>(
    folder: &Folder,
    services: &'s Services,
    credentials: &[AccountId],
) -> WholePhone<'s> {
    let mut phone = WholePhone::new(folder, services);
    phone.credentials = credentials.to_vec();
    phone.is_let_in = !credentials.is_empty();
    assert_eq!(phone.resumes(), Progress::Stands(Standstill::Rests));
    phone
}

// The process dies after each step of the second key of a phone, whose first one hung on a session that is over. What the file says of a key is never more than what the service would open by it.
#[test]
fn a_phone_that_dies_while_it_makes_a_key_makes_another_until_the_service_keeps_one() {
    let cuts = (0..=3).map(|steps| {
        let services = Services::new();
        let folder = Folder::new(&format!("key_cut_{steps}"));
        let mut keys = PhoneKeys::default();
        let mut service = KeyService::default();

        let mut phone = WholePhone::new(&folder, &services);
        phone.signs_in("John Doe");
        let first = service.open_session();
        make_key(&phone, &mut keys, &mut service, &first, 3);
        assert!(service.opens_by(&keys));

        service.open.remove(&first);
        let second = service.open_session();
        phone.signs_in("John Doe");
        make_key(&phone, &mut keys, &mut service, &second, steps);
        drop(phone);

        let next = started(&folder, &services, &[john()]);
        let opens_before = service.opens_by(&keys);
        let task_before = task(&next);
        if task_before == "makes" {
            make_key(&next, &mut keys, &mut service, &second, 3);
        }
        assert!(service.opens_by(&keys));
        assert_eq!(task(&next), "rests");
        (steps, opens_before, task_before)
    });

    // A phone that never heard that its key is kept makes another, which costs nothing.
    let expected = [
        (0, false, "makes"),
        (1, false, "makes"),
        (2, true, "makes"),
        (3, true, "rests"),
    ];
    assert_eq!(cuts.collect::<Vec<_>>(), expected);
}

// The answer to the first key comes once its person signed in again, whose session keeps no key, and once more after another key was begun.
#[test]
fn an_answer_that_is_late_or_turns_the_key_away_notes_none() {
    let services = Services::new();
    let folder = Folder::new("key_late");
    let mut keys = PhoneKeys::default();
    let mut service = KeyService::default();
    let mut phone = WholePhone::new(&folder, &services);

    phone.signs_in("John Doe");
    let first = service.open_session();
    let late = make_key(&phone, &mut keys, &mut service, &first, 2);
    phone.signs_in("John Doe");
    let kept = || ServiceAnswer::new(Some((204, b"")));
    assert_eq!(phone.device.hear_key_kept(&late, kept()).1, None);

    let second = service.open_session();
    make_key(&phone, &mut keys, &mut service, &second, 1);
    assert_eq!(phone.device.hear_key_kept(&late, kept()).1, None);
    assert_eq!(task(&phone), "makes");

    // While the service knows no such door it turns every key away.
    let turned_away = making(&phone);
    let unknown = ServiceAnswer::new(Some((404, b"")));
    assert!(phone.device.hear_key_kept(&turned_away, unknown).1.is_some());
    assert_eq!(task(&phone), "makes");

    make_key(&phone, &mut keys, &mut service, &second, 3);
    assert_eq!(task(&phone), "rests");
}

// The new phone dies after each step on its way in: four of the door's, then its session is saved, then its stores have heard. The next process comes in every time, by the session where one was saved.
#[test]
fn a_new_phone_that_dies_on_its_way_in_comes_in_at_its_next_start() {
    let cuts = (0..=6).map(|steps| {
        let services = Services::new();
        let folder = Folder::new(&format!("in_by_key_{steps}"));
        let mut old_keys = PhoneKeys::default();
        let mut service = KeyService::default();
        let mut old = WholePhone::new(&folder, &services);
        old.signs_in("John Doe");
        old.writes_page("2026-01-02");
        let old_session = service.open_session();
        make_key(&old, &mut old_keys, &mut service, &old_session, 3);

        let new_folder = folder.copied(&format!("in_by_key_{steps}_new"));
        let mut keys = old_keys.clone();
        let mut new = started(&new_folder, &services, &[]);
        let paused = SignedIn::Paused(WholePhone::person(john()));
        assert_eq!(new.device.signed_in().0, Some(paused));
        let mut door = door(&new);
        walk(&mut door, &keys, &mut service, steps);
        if steps >= 5 {
            session(&new, &door);
            new.credentials.push(john());
        }
        if steps == 6 {
            new.is_let_in = true;
            new.signs_in("John Doe");
        }
        let credentials = new.credentials.clone();
        drop(new);

        let mut next = started(&new_folder, &services, &credentials);
        let task_before = task(&next);
        if task_before == "opens" {
            comes_in(&mut next, &keys, &mut service);
        }
        let person = WholePhone::person(john());
        assert_eq!(next.device.signed_in().0, Some(SignedIn::Account(person)));
        assert_eq!(next.shown(), old.shown());

        // It makes a key of its own, and the old phone's opens a third one still.
        let new_session = service.open_session();
        make_key(&next, &mut keys, &mut service, &new_session, 3);
        assert_ne!(keys.held, old_keys.held);
        assert!(service.opens_by(&keys) && service.opens_by(&old_keys));
        task_before
    });

    let expected = [
        "opens", "opens", "opens", "opens", "opens", "makes", "makes",
    ];
    assert_eq!(cuts.collect::<Vec<_>>(), expected);
}

// The new phone came in by the old one's key, and none of its own was ever made, or even begun. Its person ends its session from the old phone, whose key still opens the account. So the lost phone must not try that key: neither now, nor after a restart, nor by a copy of itself.
#[test]
fn a_lost_phone_whose_session_was_ended_never_lets_itself_in_again() {
    for has_begun in [false, true] {
        let services = Services::new();
        let folder = Folder::new(&format!("lost_{has_begun}"));
        let mut old_keys = PhoneKeys::default();
        let mut service = KeyService::default();
        let mut old = WholePhone::new(&folder, &services);
        old.signs_in("John Doe");
        let old_session = service.open_session();
        make_key(&old, &mut old_keys, &mut service, &old_session, 3);

        let lost_folder = folder.copied(&format!("lost_{has_begun}_new"));
        let mut keys = old_keys.clone();
        let mut lost = started(&lost_folder, &services, &[]);
        let lost_session = comes_in(&mut lost, &keys, &mut service);
        if has_begun {
            make_key(&lost, &mut keys, &mut service, &lost_session, 0);
        }
        assert_eq!(keys.held, old_keys.held);

        service.open.remove(&lost_session);
        assert!(service.opens_by(&keys));
        lost.is_let_in = false;
        lost.comes_to_the_front();
        let paused = SignedIn::Paused(WholePhone::person(john()));
        assert_eq!(lost.device.signed_in().0, Some(paused.clone()));
        drop(lost);

        let copy_folder = lost_folder.copied(&format!("lost_{has_begun}_copy"));
        let copy = started(&copy_folder, &services, &[]);
        assert_eq!(task(&copy), "lets go");

        // It died before it let go of the key, and does so at its next start. No service is asked for that.
        let mut next = WholePhone::new(&lost_folder, &services);
        next.credentials = vec![john()];
        next.is_let_in = false;
        next.resumes();
        assert_eq!(task(&next), "lets go");
        assert_eq!(task(&next), "lets go");
        assert_eq!(next.device.key_let_go(&next.credentials).reports(), []);
        assert_eq!(task(&next), "rests");
        assert_eq!(next.device.signed_in().0, Some(paused));

        // Its person is back at it, and signs in by hand.
        next.is_let_in = true;
        next.signs_in("John Doe");
        let by_hand = service.open_session();
        make_key(&next, &mut keys, &mut service, &by_hand, 3);
        assert_eq!(task(&next), "rests");

        // That the key before is gone is heard once more, and says nothing of the one that is kept now.
        assert_eq!(next.device.key_let_go(&next.credentials).reports(), []);
        assert_eq!(task(&next), "rests");
    }
}

// The old phone was signed out before the new one was opened, and its key ended with its session.
#[test]
fn a_key_that_the_service_refuses_is_tried_once_and_let_go_of() {
    let services = Services::new();
    let folder = Folder::new("refused_key");
    let mut keys = PhoneKeys::default();
    let mut service = KeyService::default();
    let mut old = WholePhone::new(&folder, &services);
    old.signs_in("John Doe");
    let old_session = service.open_session();
    make_key(&old, &mut keys, &mut service, &old_session, 3);
    let new_folder = folder.copied("refused_key_new");
    service.open.remove(&old_session);

    let new = started(&new_folder, &services, &[]);
    let mut door = door(&new);
    walk(&mut door, &keys, &mut service, 4);
    assert_eq!(new.device.end_restore(&door, &[]).0, Restored::Nothing);
    drop(new);

    let next = started(&new_folder, &services, &[]);
    assert_eq!(task(&next), "lets go");
    let paused = SignedIn::Paused(WholePhone::person(john()));
    assert_eq!(next.device.signed_in().0, Some(paused));
}

#[test]
fn whoever_signed_in_by_hand_first_stays_and_the_session_of_the_key_is_ended() {
    let services = Services::new();
    let folder = Folder::new("in_by_hand");
    let mut keys = PhoneKeys::default();
    let mut service = KeyService::default();
    let mut old = WholePhone::new(&folder, &services);
    old.signs_in("John Doe");
    let old_session = service.open_session();
    make_key(&old, &mut keys, &mut service, &old_session, 3);

    let new_folder = folder.copied("in_by_hand_new");
    let mut new = started(&new_folder, &services, &[]);
    let mut door = door(&new);
    walk(&mut door, &keys, &mut service, 4);
    let of_the_key = session(&new, &door);
    new.is_let_in = true;
    new.signs_in("John Doe");

    let restored = new.device.end_restore(&door, &new.credentials).0;
    let Restored::EndsSession(ended) = restored else {
        panic!("the session of the key is wanted: {restored:?}");
    };
    assert_eq!(ended.credential.as_str(), of_the_key);

    // Nor does anybody come in where a store does not say whether they are awaited.
    let shut_folder = Folder::new("in_by_hand_shut");
    let shut_gym = shut_folder.path().join("stores/gym");
    fs::create_dir_all(&shut_gym).unwrap();
    fs::write(shut_gym.join("gym.db"), "Original entity ".repeat(100)).unwrap();
    let shut = WholePhone::new(&shut_folder, &services);
    let (restored, turn) = shut.device.end_restore(&door, &[]);
    assert!(matches!(restored, Restored::EndsSession(_)), "{restored:?}");
    assert_eq!(turn.reports().len(), 1);
}

#[test]
fn no_key_is_made_or_tried_while_the_account_changes_and_one_who_left_leaves_none() {
    let services = Services::new();
    let folder = Folder::new("no_task");
    let mut phone = WholePhone::new(&folder, &services);
    assert_eq!(task(&phone), "rests");

    phone.signs_in("John Doe");
    assert_eq!(task(&phone), "makes");
    phone.leaves("John Doe");
    assert_eq!(task(&phone), "rests");
    phone.answers_to_leave(SignOutAnswer::Keep);
    assert_eq!(phone.device.signed_in().0, Some(SignedIn::Nobody));
    assert_eq!(task(&phone), "lets go");

    // Whether the service closed the account nobody knows, and a copy of the phone asks for that alone.
    phone.signs_in("John Doe");
    phone.reach = Reach::Unreached;
    phone.deletes("John Doe");
    assert_eq!(task(&phone), "rests");
    let copy_folder = folder.copied("no_task_copy");
    let mut copy = WholePhone::new(&copy_folder, &services);
    copy.is_let_in = false;
    copy.reach = Reach::Unreached;
    copy.resumes();
    assert_eq!(task(&copy), "rests");
}
