use std::rc::Rc;

use device_kit::draft::{Draft, RecordWrite};
use device_kit::refusals::Refusals;
use device_kit::syncing::orders::Heard;
use device_testing::phone::Phone;
use device_testing::service::{self, Service};
use sync_core::id::ScopeRef;
use sync_replica::model::notice::ReadNotice;
use sync_replica_sqlite::errors::TurnError;
use sync_replica_sqlite::function::{
    Drafted, LentStore, ReadingFunction, WritePlan, WritingDesk, WritingFunction,
};

use crate::pages::{Folder, Person, WhoseItIs};

// The words of a day over those they were typed over, and the refusals they carry on.
#[derive(Clone)]
struct WriteWords {
    words: String,
    over: String,
    let_go: Vec<ReadNotice>,
}

impl WritingFunction for WriteWords {
    type Answer = ();

    fn run(self, desk: &mut WritingDesk<'_, '_>) -> Result<Drafted<()>, TurnError> {
        let page =
            RecordWrite::new("page", "2026-01-01").with_text("body", &self.words, &self.over);
        let draft = Draft::new().with(page).letting_go(&self.let_go);

        let scope = ScopeRef::new("self/journal").unwrap();
        let gesture = draft.gesture(desk.store().registry(), &scope)?;
        Ok(Drafted::new((), Some(gesture)))
    }
}

#[derive(Clone)]
pub struct ReadRefusals;

impl ReadingFunction for ReadRefusals {
    type Answer = Refusals;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<Refusals, TurnError> {
        Refusals::read(store, "journal")
    }
}

fn writes(phone: &mut Phone, words: &str, over: &str, let_go: &[ReadNotice]) {
    let binding = phone.store().read(WhoseItIs).unwrap().into_parts().0;
    let write = WriteWords {
        words: words.to_owned(),
        over: over.to_owned(),
        let_go: let_go.to_vec(),
    };

    phone.store().write(WritePlan::new(binding, phone.moment()), write).unwrap();
    phone.step();
}

fn refusals(phone: &Phone) -> Refusals {
    phone.store().read(ReadRefusals).unwrap().into_parts().0
}

// Each refusal by its code and its scope, with the length of the text it holds and of the one that was typed over.
fn told(refusals: &Refusals) -> Vec<String> {
    let told = refusals.all().iter().map(|refusal| {
        let [record] = refusal.records() else {
            panic!("a page is one record");
        };
        let written = record.written().to_json();
        let body = written.get("x").unwrap().get("body").unwrap();
        let words = body.get("text").unwrap().as_str().unwrap().len();
        let over = body.get("base").unwrap().get("text").unwrap().as_str().unwrap().len();
        format!("{} {}: {words} over {over}", refusal.code(), record.scope())
    });
    told.collect()
}

// Two phones write a day at once, and the two together are longer than a page may be. The second phone's words then stand in a refusal alone, with the text they were typed over. It is told until a later save carries it, or until it is let go of by itself, and letting go of it once more is well too.
#[test]
fn what_the_service_refused_is_told_until_it_is_carried_on_or_let_go_of() {
    let service: Rc<dyn Service> = Rc::from(service::journal());
    let first_folder = Folder::new("refused_first");
    let second_folder = Folder::new("refused_second");
    let mut first = first_folder.phone(&service);
    let mut second = second_folder.phone(&service);
    for phone in [&mut first, &mut second] {
        phone.signs_in("John Doe");
        phone.run(1_000);
    }

    let long = |word: &str| word.repeat(16_000);
    writes(&mut first, &long("first "), "", &[]);
    first.run(1_000);
    writes(&mut second, &long("later "), "", &[]);
    let before = second.changes();
    second.receive_next();
    second.step();
    assert_eq!(second.changes(), before + 1);
    second.run(1_000);
    let refused = refusals(&second);
    assert_eq!(told(&refused), ["too-large self/journal: 96000 over 0"]);
    assert_eq!(refusals(&first), Refusals::default());

    // Carried on as it was, it is refused again, and stands in one refusal and not in two.
    let carried_on = [refused.all()[0].as_read().clone()];
    writes(&mut second, &long("later "), "", &carried_on);
    assert_eq!(refusals(&second), Refusals::default());
    second.hear(Heard::InFront);
    second.run(1_000);
    let again = refusals(&second);
    assert_eq!(told(&again), ["too-large self/journal: 96000 over 0"]);
    assert_ne!(again.all()[0].as_read(), refused.all()[0].as_read());

    let given_up = [again.all()[0].as_read().clone()];
    second.store().let_go(&given_up).unwrap();
    assert_eq!(refusals(&second), Refusals::default());
    second.store().let_go(&given_up).unwrap();
}
