use std::collections::{BTreeMap, BTreeSet, HashSet};

use echoes::answers::{Refusal, WorkerPause};
use echoes::batch::{EchoBatch, Sweep};
use echoes::derivation::{Claim, DueAccount};
use echoes::echo_account::{EchoAccount, EchoesAnswer};
use echoes::echo_page::{BodyHash, Derivation, DueCause, EchoPage, Settlement};
use echoes::errors::StepError;
use echoes::ids::{AccountId, PassageId};
use echoes::page_cut::PageCut;
use echoes::page_saves::PageSaves;
use echoes::passages::Atoms;
use echoes::reconcile::{PagePassages, ReconciledPassages, StoredPassage};
use echoes::retrieval::{EmbeddedPassage, Embedding};
use echoes::rules::SelectionRules;
use echoes::selection::PageSelection;
use echoes::verdicts::{Curation, CuratorQuestion, Verdict};
use echoes::versions::{EmbedVersion, JudgeVersion, PipelineVersions, SegmentVersion};
use echoes::work::Work;
use product_journal::clock::EpochMillis;
use product_journal::day::Day;
use product_journal::document::{Document, Source};

use crate::store::Store;

// How often the walk came to each situation the rules are about.
#[derive(Clone, Debug, Default)]
pub struct Met(BTreeMap<&'static str, usize>);

impl Met {
    pub fn count(&mut self, situation: &'static str) {
        *self.0.entry(situation).or_default() += 1;
    }

    pub fn add(&mut self, other: &Met) {
        for (situation, times) in &other.0 {
            *self.0.entry(situation).or_default() += times;
        }
    }

    pub fn times(&self, situation: &str) -> usize {
        self.0.get(situation).copied().unwrap_or(0)
    }

    pub fn missing(&self) -> Vec<&'static str> {
        let situations = [
            "a page saved while claimed",
            "a page left without writing",
            "a page left without writing while claimed",
            "a delete that met other words",
            "older words gone at once",
            "a late answer refused",
            "a stale write refused",
            "a lapsed claim taken over",
            "a claim lost by a start",
            "an answer refused after a no",
            "a page cut alone",
            "a page placed alone",
            "a free derivation",
            "a page declined",
            "a page at rest",
            "a page at its limit",
            "an account held back",
            "an account off",
            "an account refused as off",
            "a clock set back",
            "a pause",
            "a match changed",
            "a history changed",
            "a version moved",
        ];
        situations.into_iter().filter(|situation| self.times(situation) == 0).collect()
    }
}

// What a call was made with: the page's body, and the passages of the account as they were.
struct Asked {
    body: String,
    newest: Vec<EmbeddedPassage>,
}

// A worker with a claim and, once it has asked for something, what it asked with.
struct Worker {
    claim: Claim,
    claimed_at: EpochMillis,
    // How often the page had been saved or claimed by then, its own claim among them.
    moves: usize,
    is_cut_paid: bool,
    asked: Option<Asked>,
}

// The days, by their number, in the order their pages were cut alone and judged.
#[derive(Default)]
pub struct Served {
    pub cut: Vec<usize>,
    pub judged: Vec<usize>,
}

pub struct World {
    random: u64,
    now: EpochMillis,
    versions: PipelineVersions,
    pause: WorkerPause,
    store: Store,
    workers: Vec<Worker>,
    days: usize,
    // The days, by their number, for whose pages no call is answered.
    silent: BTreeSet<usize>,
    // What each page says now, and what it said when it was last judged or declined.
    bodies: BTreeMap<(AccountId, Day), String>,
    ended: BTreeMap<(AccountId, Day), String>,
    // Pages whose past has moved since they were judged.
    outdated: BTreeSet<(AccountId, Day)>,
    // The body each page's passages were cut from, and the segmenter that was paid for it.
    cut: BTreeMap<(AccountId, Day), (String, SegmentVersion)>,
    // When each derivation was claimed that may have been paid for.
    judgements: BTreeMap<(AccountId, Day), Vec<EpochMillis>>,
    busiest_day: usize,
    moves: BTreeMap<(AccountId, Day), usize>,
    // Why each page was owed after the step before.
    causes: BTreeMap<(AccountId, Day), Option<DueCause>>,
    // The claims that were seen past their end. A clock set back makes one look alive again.
    lapsed: BTreeSet<(AccountId, Day, EpochMillis)>,
    served: Served,
    unanswered: BTreeMap<usize, usize>,
    met: Met,
}

impl World {
    // Two accounts of twelve days, saved and answered at random.
    pub fn new(seed: u64) -> World {
        let mut world = World::empty(seed, 12);
        for name in ["John Doe", "Jane Roe"] {
            world.store.save_account(EchoAccount::first(AccountId::new(name)));
            world.answer(name, true);
        }

        world
    }

    // One account whose person turned Echoes on, and nothing written yet.
    pub fn alone(days: usize) -> World {
        let mut world = World::empty(1, days);
        world.store.save_account(EchoAccount::first(AccountId::new("John Doe")));
        world.answer("John Doe", true);
        world
    }

    // One account of so many days, all written days ago, whose person turns Echoes on now. The segmenter is asked about each.
    pub fn backlog(days: usize) -> World {
        let mut world = World::empty(1, days);
        world.store.save_account(EchoAccount::first(AccountId::new("John Doe")));
        for number in 0..days {
            world.write(number, &format!("Big task number{number}. It rained."));
        }

        world.wait(3 * EpochMillis::DAY_MILLIS);
        world.answer("John Doe", true);
        world
    }

    fn empty(seed: u64, days: usize) -> World {
        World {
            random: seed,
            now: EpochMillis::new(20_463 * EpochMillis::DAY_MILLIS),
            versions: World::versions("apart", "first"),
            pause: WorkerPause::NONE,
            store: Store::default(),
            workers: Vec::new(),
            days,
            silent: BTreeSet::new(),
            bodies: BTreeMap::new(),
            ended: BTreeMap::new(),
            outdated: BTreeSet::new(),
            cut: BTreeMap::new(),
            judgements: BTreeMap::new(),
            busiest_day: 0,
            moves: BTreeMap::new(),
            causes: BTreeMap::new(),
            lapsed: BTreeSet::new(),
            served: Served::default(),
            unanswered: BTreeMap::new(),
            met: Met::default(),
        }
    }

    pub fn met(&self) -> &Met {
        &self.met
    }

    // One thing that happens, after which every promise still holds.
    pub fn step(&mut self) {
        let name = ["John Doe", "Jane Roe"][self.below(2)];
        match self.below(100) {
            0..=24 => {
                let number = self.below(self.days);
                let body = self.body();
                let is_delete = self.below(8) == 0;
                self.save(name, number, body, is_delete);
            }
            25..=27 => {
                let is_on = self.below(4) > 0;
                self.answer(name, is_on);
            }
            28..=29 => self.restart(),
            30..=45 => self.claim_next(),
            46..=79 => {
                let refusal = self.refusal();
                self.work(refusal);
            }
            80..=81 => {
                let most = [60, 7_200][self.below(2)];
                let seconds = 1 + self.below(most) as u64;
                self.now = EpochMillis::new(self.now.millis() - seconds * 1_000);
                self.met.count("a clock set back");
            }
            82..=94 => {
                let seconds = 1 + self.below(600) as u64;
                self.wait(seconds * 1_000);
            }
            _ => {
                let hours = 1 + self.below(9) as u64;
                self.wait(hours * 3_600_000);
            }
        }

        self.check();
    }

    // The writer's own rush: a save, a claim and its answers every few minutes.
    pub fn rush(&mut self) {
        let number = self.below(self.days);
        let body = self.body();
        self.save("John Doe", number, body, false);
        self.wait(9_000);

        self.serve();
        self.wait(180_000);
    }

    pub fn write(&mut self, number: usize, body: &str) {
        self.save("John Doe", number, body.to_owned(), false);
    }

    pub fn wait(&mut self, millis: u64) {
        self.now = self.now.plus_millis(millis);
    }

    // The claim that is next, and every answer to it.
    pub fn serve(&mut self) {
        self.claim_next();
        while !self.workers.is_empty() {
            self.work(None);
        }

        self.check();
    }

    // So many hours in which the worker looks for a page every ten minutes, and another account's calls are answered.
    pub fn live(&mut self, hours: u64) {
        for _ in 0..hours * 6 {
            self.wait(600_000);
            self.answer_elsewhere();
            self.serve();
        }
    }

    // From now on no call is answered for the pages of these days, and every other is.
    pub fn silence(&mut self, numbers: BTreeSet<usize>) {
        self.silent = numbers;
    }

    // How often each page was asked about in vain since this was last asked, by its day's number.
    pub fn take_unanswered(&mut self) -> BTreeMap<usize, usize> {
        std::mem::take(&mut self.unanswered)
    }

    // An account that is not in this world is answered, and the next pause is a first one again.
    pub fn answer_elsewhere(&mut self) {
        if self.pause.until() <= self.now {
            self.pause = WorkerPause::NONE;
        }
    }

    // Whether there was a page to claim. Its writer goes on before the first answer comes.
    pub fn interrupt(&mut self, number: usize, body: &str) -> bool {
        self.claim_next();
        let is_claimed = !self.workers.is_empty();
        self.work(None);
        self.wait(6_000);
        self.write(number, body);
        self.work(None);

        self.check();
        is_claimed
    }

    pub fn move_versions(&mut self, segment: &str, embed: &str) {
        self.versions = World::versions(segment, embed);
    }

    // What was cut alone and judged since this was last asked.
    pub fn take_served(&mut self) -> Served {
        std::mem::take(&mut self.served)
    }

    // The days, by their number, that a page's stored echoes point at.
    pub fn echoes(&self, number: usize) -> BTreeSet<usize> {
        let key = (AccountId::new("John Doe"), World::day(number));
        let days = self.store.echoes.get(&key).into_iter().flat_map(BTreeMap::values);
        days.map(|day| self.number(*day)).collect()
    }

    // Everyone stops writing and every call is answered, until nothing is owed.
    pub fn settle(&mut self) {
        for account in self.store.accounts.keys().cloned().collect::<Vec<_>>() {
            self.answer(account.as_str(), true);
        }

        for _ in 0..20_000 {
            self.serve();
            if !self.is_owed() {
                return;
            }
            self.wait(600_000);
        }

        panic!("a page is owed for ever");
    }

    fn is_owed(&self) -> bool {
        self.store.pages.values().any(|page| page.cause().is_some())
    }

    fn number(&self, day: Day) -> usize {
        (0..self.days).find(|number| World::day(*number) == day).unwrap()
    }

    // The most derivations an account began within one day.
    pub fn busiest_day(&self) -> usize {
        self.busiest_day
    }

    fn next(&mut self) -> u64 {
        self.random = self.random.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mixed = (self.random ^ (self.random >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        mixed ^ (mixed >> 31)
    }

    fn below(&mut self, end: usize) -> usize {
        (self.next() % end as u64) as usize
    }

    // The segmenter named "joined" makes one unit of a page, where "apart" leaves every sentence to itself.
    fn versions(segment: &str, embed: &str) -> PipelineVersions {
        PipelineVersions::new(
            SegmentVersion::new(segment),
            EmbedVersion::new(embed),
            JudgeVersion::new("one"),
        )
    }

    // Two of a month, so that every page is far enough from the next to echo it.
    fn day(number: usize) -> Day {
        let year = 2020 + number / 24;
        let month = number / 2 % 12 + 1;
        let day = number % 2 * 14 + 1;
        Day::new(&format!("{year}-{month:02}-{day:02}")).unwrap()
    }

    // Now and then blank, now and then what no model can read, else sentences that share a word with other pages.
    fn body(&mut self) -> String {
        let topics = ["rust", "marta", "garden", "tickets", "lisbon", "piano"];
        let turns = [
            "slowly", "forever", "badly", "quietly", "jokingly", "maybe", "why", "hooray",
        ];

        match self.below(12) {
            0 => " ".to_owned(),
            1 => "unreadable marathon. ".repeat(30),
            _ => {
                let mut sentences = Vec::new();
                for _ in 0..1 + self.below(3) {
                    let topic = topics[self.below(topics.len())];
                    let turn = turns[self.below(turns.len())];
                    sentences.push(format!("{topic} {turn}."));
                }
                sentences.join(" ")
            }
        }
    }

    // Mostly none. An outage pauses the worker, so the refusals that do are the rarer.
    fn refusal(&mut self) -> Option<Refusal> {
        let refusals = [
            Refusal::Declined,
            Refusal::Unusable,
            Refusal::Unusable,
            Refusal::Unusable,
            Refusal::Unusable,
            Refusal::Unusable,
            Refusal::ResultGone,
            Refusal::ProviderFailed,
            Refusal::EmbedderFailed,
            Refusal::SubjectExhausted,
            Refusal::AccountBusy,
            Refusal::ServiceUnavailable,
            Refusal::NoAnswer,
            Refusal::PassExpired,
            Refusal::PassRefused,
            Refusal::Unexpected,
            Refusal::EchoesOff,
            Refusal::AccountGone,
            Refusal::Stopping,
        ];

        let refusal = refusals[self.below(refusals.len())];
        (self.below(3) == 0).then_some(refusal)
    }

    // The platform lets the time of an account's answers only rise, whatever its clock does.
    fn answer(&mut self, name: &str, is_on: bool) {
        let account = self.store.accounts[&AccountId::new(name)].clone();
        let after_the_last =
            account.answer().map_or(self.now, |answer| answer.answered_at().plus_millis(1));
        let answered_at = self.now.max(after_the_last);

        let mut batch = EchoBatch::new();
        batch.save_account(account.hear(EchoesAnswer::new(is_on, answered_at)).unwrap());
        assert!(self.store.write(&batch));
        self.forget_cuts();
    }

    // One admission of one page. A delete that met another device's words leaves those, and may leave the page as it was.
    fn save(&mut self, name: &str, number: usize, body: String, is_delete: bool) {
        let account = AccountId::new(name);
        let key = (account.clone(), World::day(number));
        let document = Document::new(body.clone(), Source::Typed);
        let has_writing = document.has_writing();

        if let Some(page) = self.store.pages.get(&key)
            && page.is_claimed(self.now)
            && page.content().body() != BodyHash::new(&body)
        {
            self.met.count(if has_writing {
                "a page saved while claimed"
            } else {
                "a page left without writing while claimed"
            });
        }

        let documents = BTreeMap::from([(key.1, document)]);
        let forgotten = is_delete.then_some(key.1).into_iter().collect();
        let saves = PageSaves::new(account, self.now, documents, forgotten);
        let held = self.store.find_pages(&key.0, &saves.locks());
        let batch = saves.follow(self.store.accounts.get(&key.0), held);
        let findable = self.store.findable(&key);
        assert!(self.store.write(&batch));

        self.bodies.insert(key.clone(), body);
        if batch.pages().contains_key(&key) {
            *self.moves.entry(key.clone()).or_default() += 1;
        }
        self.forget_cuts();

        // Without Echoes the later pages are looked at again once this one is cut again.
        let is_deleted = is_delete || !has_writing;
        if is_deleted && self.store.findable(&key) != findable {
            self.outdate_later(&key);
        }
        if is_delete && has_writing {
            self.met.count("a delete that met other words");
        }
        if !has_writing {
            self.met.count("a page left without writing");
            self.end(&key);
        }
    }

    // A page whose passages went is cut again, though it says once more what they were cut from.
    fn forget_cuts(&mut self) {
        let cut_count = self.cut.len();
        self.cut.retain(|key, _| self.store.pages[key].cut().is_some());

        if self.cut.len() < cut_count {
            self.met.count("older words gone at once");
        }
    }

    // The pages of later days that were judged with this one as it was.
    fn outdate_later(&mut self, key: &(AccountId, Day)) {
        let later = self.store.pages.iter().filter(|((account, day), page)| {
            *account == key.0 && *day > key.1 && page.content().has_writing()
        });
        let judged =
            later.map(|(page, _)| page.clone()).filter(|page| self.ended.contains_key(page));

        self.outdated.extend(judged.collect::<Vec<_>>());
    }

    // Mostly a deploy that moved a version. No worker is left, and every claim is given up.
    fn restart(&mut self) {
        self.workers.clear();
        self.pause = WorkerPause::NONE;
        if self.below(3) > 0 {
            let segment = ["apart", "joined"][self.below(2)];
            let embed = ["first", "second"][self.below(2)];
            self.move_versions(segment, embed);
        }

        let pages: Vec<EchoPage> = self.store.pages.values().cloned().collect();
        for page in pages.into_iter().filter(|page| page.claimed_until().is_some()) {
            self.met.count("a claim lost by a start");
            self.store.save_page(page.lose(self.now));
        }
    }

    fn claim_next(&mut self) {
        if self.now < self.pause.until() || self.workers.len() == 4 {
            return;
        }

        let accounts: Vec<&EchoAccount> = self.store.accounts.values().collect();
        let all: Vec<DueAccount> = accounts.iter().map(|account| self.store.due(account)).collect();
        let few: Vec<DueAccount> = accounts
            .iter()
            .map(|account| self.store.due_in_few_rows(account, &self.versions, self.now))
            .collect();
        let next = DueAccount::claim_first(all, &self.versions, self.now);
        assert_eq!(next, DueAccount::claim_first(few, &self.versions, self.now));

        let Some(claim) = next else {
            self.reopen_outdated();
            return;
        };

        let key = (claim.account().account().clone(), claim.page().day());
        let held = &self.store.pages[&key];
        assert!(
            !held.is_claimed(self.now),
            "a page is claimed twice at once"
        );
        if held.claimed_until().is_some() {
            self.met.count("a lapsed claim taken over");
        }
        match claim.work() {
            Work::Derive => self.count_judgement(&key),
            Work::CutAlone => {
                self.served.cut.push(self.number(key.1));
                self.met.count("a page cut alone");
            }
            Work::PlaceAlone => self.met.count("a page placed alone"),
        }

        assert!(self.store.write(&claim.begin()));
        let moves = self.moves.entry(key).or_default();
        *moves += 1;
        self.workers.push(Worker {
            claim,
            claimed_at: self.now,
            moves: *moves,
            is_cut_paid: false,
            asked: None,
        });
    }

    fn count_judgement(&mut self, key: &(AccountId, Day)) {
        let lately = |times: &Vec<EpochMillis>| {
            let day_ends = times.iter().map(|time| time.plus_millis(EpochMillis::DAY_MILLIS));
            day_ends.filter(|end| self.now < *end).count()
        };
        let of_the_account = self.judgements.iter().filter(|((account, _), _)| *account == key.0);
        let in_all = of_the_account.map(|(_, times)| lately(times)).sum::<usize>() + 1;
        let of_the_page = self.judgements.get(key).map_or(0, lately) + 1;

        assert!(of_the_page <= 4, "a page past its day");
        assert!(in_all <= 160, "an account past its day");
        let is_saved_lately = self.store.pages[key].is_saved_lately(self.now);
        assert!(
            is_saved_lately || in_all <= 120,
            "an older page takes what is kept for today's"
        );

        self.busiest_day = self.busiest_day.max(in_all);
        self.judgements.entry(key.clone()).or_default().push(self.now);
    }

    // A derivation for which nobody was asked cost nothing, and is no judgement of its day.
    fn uncount_free(&mut self, key: &(AccountId, Day), is_paid: bool, claimed_at: EpochMillis) {
        if !is_paid {
            self.met.count("a free derivation");
            let times = self.judgements.get_mut(key).unwrap();
            times.retain(|time| *time != claimed_at);
        }
    }

    fn reopen_outdated(&mut self) {
        let writing: Vec<AccountId> = self
            .store
            .pages
            .values()
            .filter(|page| page.is_saved_lately(self.now))
            .map(|page| page.account().clone())
            .collect();

        let mut batch = EchoBatch::new();
        for account in &writing {
            let served = self.versions.clone();
            batch.sweep(
                account,
                Sweep::Outdated {
                    served,
                    now: self.now,
                },
            );
        }
        assert!(self.store.write(&batch));
    }

    // One worker asks, or takes the answer to what it asked before.
    fn work(&mut self, refusal: Option<Refusal>) {
        if self.workers.is_empty() {
            return;
        }
        let place = self.below(self.workers.len());
        let mut worker = self.workers.swap_remove(place);
        let key = (
            worker.claim.account().account().clone(),
            worker.claim.page().day(),
        );

        // It asks with the rows as they stand, and gives up where the page is no longer its own.
        let Some(asked) = worker.asked.take() else {
            let is_held =
                worker.claim.page().claimed_until() == self.store.pages[&key].claimed_until();
            if is_held && worker.claim.page().is_claimed(self.now) {
                worker.claim = self.reloaded(worker.claim, &key);
                let body = self.bodies[&key].clone();
                let segment = self.versions.segment().clone();
                let is_free = worker.claim.page().is_segmented(&segment);
                let is_stored = self.cut.get(&key) == Some(&(body.clone(), segment));
                assert!(is_free || !is_stored, "a cut is paid for twice");

                let newest = self.store.find_newest(&key.0, self.versions.embed());
                worker.asked = Some(Asked { body, newest });
                self.workers.push(worker);
            }
            return;
        };

        let number = self.number(key.1);
        let is_silent = self.silent.contains(&number);
        let is_unreadable = asked.body.starts_with("unreadable");
        let refusal = refusal
            .or(is_silent.then_some(Refusal::NoAnswer))
            .or(is_unreadable.then_some(Refusal::Unusable));
        if let Some(refusal) = refusal {
            if refusal == Refusal::NoAnswer {
                *self.unanswered.entry(number).or_default() += 1;
            }
            self.refuse(worker, &key, refusal);
            return;
        }

        if worker.claim.page().is_cut(&self.versions) {
            self.judge(worker, &key, asked);
        } else {
            self.cut(worker, &key, &asked.body);
        }
    }

    fn reloaded(&self, claim: Claim, key: &(AccountId, Day)) -> Claim {
        let account = self.store.accounts[&key.0].clone();
        let page = self.store.pages[key].clone();
        claim.reloaded(account, page)
    }

    fn refuse(&mut self, worker: Worker, key: &(AccountId, Day), refusal: Refusal) {
        let work = worker.claim.work();
        let claim = self.reloaded(worker.claim, key);
        let batch = claim.refuse(refusal, &self.versions, self.now);
        assert!(self.store.write(&batch));
        self.forget_cuts();

        self.pause = self.pause.after(refusal, self.now);
        if self.now < self.pause.until() {
            self.met.count("a pause");
        }
        if !self.store.accounts[&key.0].may_be_served(self.now) {
            self.met.count("an account held back");
        }

        // Said here again, for what a call may have cost is not for the crate alone to decide.
        let is_unmade = [
            Refusal::SubjectExhausted,
            Refusal::AccountBusy,
            Refusal::ServiceUnavailable,
            Refusal::PassExpired,
            Refusal::PassRefused,
            Refusal::Unexpected,
            Refusal::EchoesOff,
            Refusal::AccountGone,
            Refusal::Stopping,
        ]
        .contains(&refusal);
        let is_own = batch.pages().contains_key(key);
        if is_own && work == Work::Derive && is_unmade {
            let times = self.judgements.get_mut(key).unwrap();
            times.retain(|time| *time != worker.claimed_at);
        }
        if refusal == Refusal::EchoesOff && !self.store.accounts[&key.0].answer().unwrap().is_on() {
            self.met.count("an account refused as off");
        }

        match self.store.pages[key].derivation() {
            Derivation::Settled(Settlement::Declined) if is_own => {
                self.met.count("a page declined");
                self.end(key);
            }
            Derivation::Resting if is_own => {
                self.met.count("a page at rest");
                self.end(key);
            }
            Derivation::Settled(_)
            | Derivation::Resting
            | Derivation::Due { .. }
            | Derivation::Claimed { .. } => {}
        }
    }

    fn cut(&mut self, worker: Worker, key: &(AccountId, Day), asked: &str) {
        let (cut, placed) = self.placed(key, asked);
        let days = self.store.find_days_pointing_at(&key.0, key.1);
        let pointing =
            days.into_iter().map(|day| self.store.pages[&(key.0.clone(), day)].clone()).collect();

        let claim = self.reloaded(worker.claim, key);
        let batch = match claim.clone().cut(&cut, placed, pointing, &self.versions, self.now) {
            Ok(batch) => batch,
            Err(error) => {
                self.refused_late(key, error, worker.moves, worker.claimed_at);
                return;
            }
        };
        assert_eq!(
            asked, self.bodies[key],
            "passages are stored from a body the page has no more"
        );
        assert!(
            self.store.accounts[&key.0].is_on(),
            "passages are stored after a no"
        );
        let findable = self.store.findable(key);
        assert!(self.store.write(&batch));

        self.cut.insert(
            key.clone(),
            (asked.to_owned(), self.versions.segment().clone()),
        );
        if self.store.findable(key) != findable {
            self.outdate_later(key);
        }
        if claim.work() == Work::Derive {
            self.workers.push(Worker {
                claim,
                is_cut_paid: cut.is_paid(),
                asked: None,
                ..worker
            });
        }
    }

    fn judge(&mut self, worker: Worker, key: &(AccountId, Day), asked: Asked) {
        let Asked { body, newest } = asked;
        let page: Vec<EmbeddedPassage> =
            newest.iter().filter(|passage| passage.day() == key.1).cloned().collect();
        let rules = SelectionRules::SHIPPED;
        let selection = PageSelection::new(&page, &newest, &HashSet::new(), &rules, 0);
        let question = CuratorQuestion::new(&page, &newest, selection.pairings());
        let verdicts: Vec<Verdict> =
            (1..=10).map(|pairing| Verdict::new(pairing, true, 0.9, true)).collect();
        let curation = Curation::new(&selection, question.as_ref(), &verdicts);

        // First with the rows it asked with. Where one has moved the batch is refused whole, and it decides again.
        let is_paid = worker.is_cut_paid;
        let is_asked = question.is_some();
        let versions = &self.versions;
        let stale = worker.claim.clone().judge(curation.clone(), is_paid, versions, self.now);
        if stale.is_ok_and(|batch| self.store.write(&batch)) {
            self.uncount_free(key, is_asked || is_paid, worker.claimed_at);
            self.end_judged(key, &body);
            return;
        }

        self.met.count("a stale write refused");
        let claim = self.reloaded(worker.claim, key);
        match claim.judge(curation, is_paid, &self.versions, self.now) {
            Ok(batch) => {
                assert!(self.store.write(&batch));
                self.uncount_free(key, is_asked || is_paid, worker.claimed_at);
                self.end_judged(key, &body);
            }
            Err(error) => self.refused_late(key, error, worker.moves, worker.claimed_at),
        }
    }

    // Only a no, a save, a lapse or another's claim makes an answer late, and the page is owed all the same.
    fn refused_late(
        &mut self,
        key: &(AccountId, Day),
        error: StepError,
        moves: usize,
        claimed_at: EpochMillis,
    ) {
        if error == (StepError::EchoesOff { day: key.1 }) {
            self.met.count("an answer refused after a no");
            assert!(!self.store.accounts[&key.0].is_on(), "a yes is refused");
            return;
        }

        self.met.count("a late answer refused");
        let is_lapsed = claimed_at.plus_millis(EchoPage::LEASE_MILLIS) <= self.now;
        assert!(
            is_lapsed || self.moves[key] > moves,
            "an answer in time is refused"
        );
    }

    // Judged by what was asked, and by passages cut from it: both have to be the body the page has.
    fn end_judged(&mut self, key: &(AccountId, Day), asked: &str) {
        let body = &self.bodies[key];
        let served = (body.clone(), self.versions.segment().clone());
        assert_eq!(asked, body, "a page is judged from a body it has no more");
        assert_eq!(
            self.cut[key], served,
            "a page is judged by passages it has no more"
        );
        assert!(
            self.store.accounts[&key.0].is_on(),
            "echoes are stored after a no"
        );

        self.served.judged.push(self.number(key.1));
        self.end(key);
    }

    fn end(&mut self, key: &(AccountId, Day)) {
        self.ended.insert(key.clone(), self.bodies[key].clone());
        self.outdated.remove(key);
    }

    // What the body is cut into, and the same once the embedder has placed what is new of it.
    fn placed(&self, key: &(AccountId, Day), body: &str) -> (PageCut, PagePassages) {
        let stored = self.store.passages.get(key).map_or(vec![], |placed| placed.rows.clone());
        let page = &self.store.pages[key];
        let atoms = Atoms::new(body);
        let cut = match PageCut::free(page, &atoms, &stored, self.versions.segment()) {
            Some(cut) => cut,
            None => {
                let is_joined = self.versions.segment().as_str() == "joined";
                let last = if is_joined {
                    1
                } else {
                    atoms.passages().len() as i64
                };
                let starts: Vec<i64> = (1..=last).collect();
                PageCut::paid(&atoms, &starts).unwrap()
            }
        };

        let fresh = cut.passages().to_vec();
        let reconciled = ReconciledPassages::new(&stored, fresh, self.versions.embed());
        let embeddings: Vec<Embedding> =
            reconciled.unplaced().into_iter().map(World::embedding).collect();
        (cut, reconciled.place(embeddings).unwrap())
    }

    // How often each letter stands in the text: the more letters two share, the closer they lie.
    fn embedding(text: &str) -> Embedding {
        let mut components = vec![0.0; 26];
        for letter in text.bytes().filter(u8::is_ascii_lowercase) {
            components[usize::from(letter - b'a')] += 1.0;
        }

        Embedding::new(components).unwrap()
    }

    fn check(&mut self) {
        let lapsed = self.store.pages.iter().filter_map(|((account, day), page)| {
            let until = page.claimed_until().filter(|until| *until <= self.now)?;
            Some((account.clone(), *day, until))
        });
        self.lapsed.extend(lapsed);

        for account in self.store.accounts.values() {
            let id = account.account();
            let pages = self.store.pages.values().filter(|page| page.account() == id);
            let claimed = pages
                .filter(|page| {
                    let claim = page.claimed_until().map(|until| (id.clone(), page.day(), until));
                    page.is_claimed(self.now)
                        && claim.is_some_and(|claim| !self.lapsed.contains(&claim))
                })
                .count();
            assert!(claimed <= 1, "an account has two pages at work");

            assert!(account.cuts().count() <= EchoAccount::BACKLOG_CUTS_A_MONTH);
            if account.answer().is_some_and(|answer| !answer.is_on()) {
                self.met.count("an account off");
            }
        }

        let rows = self.store.passages.values().flat_map(|placed| &placed.rows);
        let stored: BTreeSet<PassageId> = rows.map(StoredPassage::id).collect();
        for echo in self.store.echoes.values().flat_map(BTreeMap::keys) {
            let is_whole = stored.contains(&echo.trigger()) && stored.contains(&echo.matched());
            assert!(is_whole, "an echo is left of a passage that is gone");
        }

        for (key, page) in &self.store.pages {
            assert_eq!(page.content().body(), BodyHash::new(&self.bodies[key]));
            if page.cut().is_none() {
                assert!(
                    !self.store.passages.contains_key(key),
                    "a passage is stored after its page was cleared"
                );
            }
            if !page.content().has_writing() {
                assert_eq!(page.cut(), None, "a page without writing has passages");
                assert_eq!(page.cause(), None, "a page without writing is owed a look");
            }
            let is_on = self.store.accounts[&key.0].is_on();
            assert!(
                is_on || !page.has_older_passages(),
                "what was edited out is kept while Echoes is off"
            );

            let is_left_alone = matches!(
                page.derivation(),
                Derivation::Settled(_) | Derivation::Resting
            );
            assert!(
                !(is_left_alone && page.has_older_passages()),
                "a page that is owed no look keeps what was edited out"
            );

            let was_outdated = self.causes.get(key) == Some(&Some(DueCause::VersionMoved));
            let is_brought_forward = matches!(
                page.cause(),
                Some(DueCause::MatchChanged | DueCause::HistoryChanged)
            );
            assert!(
                !(was_outdated && is_brought_forward),
                "a page due by its version is owed another look for each neighbour"
            );

            match page.cause() {
                Some(cause) => self.met.count(match cause {
                    DueCause::Saved { .. } => "a page saved",
                    DueCause::MatchChanged => "a match changed",
                    DueCause::HistoryChanged => "a history changed",
                    DueCause::VersionMoved => "a version moved",
                }),
                None => {
                    assert_eq!(
                        self.ended.get(key),
                        self.bodies.get(key),
                        "a save is forgotten"
                    );
                    let is_derived = page.derivation() == Derivation::Settled(Settlement::Derived);
                    assert!(
                        !is_derived || !self.outdated.contains(key),
                        "a change is forgotten"
                    );
                }
            }
            if page.judged().has_room_at() > self.now {
                self.met.count("a page at its limit");
            }
        }

        let causes = self.store.pages.iter().map(|(key, page)| (key.clone(), page.cause()));
        self.causes = causes.collect();
    }
}
