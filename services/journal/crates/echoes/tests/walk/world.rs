use std::collections::{BTreeMap, BTreeSet, HashSet};

use echoes::answers::{Refusal, WorkerPause};
use echoes::batch::{EchoBatch, Reopening};
use echoes::derivation::{Claim, DueAccount};
use echoes::echo_account::{EchoAccount, EchoesAnswer};
use echoes::echo_page::{BodyHash, Derivation, DueCause, EchoPage, Settlement};
use echoes::ids::{AccountId, PassageId};
use echoes::passages::Atoms;
use echoes::reconcile::{PagePassages, ReconciledPassages, StoredPassage};
use echoes::retrieval::{EmbeddedPassage, Embedding};
use echoes::rules::SelectionRules;
use echoes::selection::PageSelection;
use echoes::verdicts::{Curation, CuratorQuestion, Verdict};
use echoes::versions::{EmbedVersion, JudgeVersion, PipelineVersions, SegmentVersion};
use echoes::work::Work;
use pages::clock::EpochMillis;
use pages::day::Day;
use pages::document::{HeldDocument, Source};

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
            "a late answer refused",
            "a stale write refused",
            "a lapsed claim taken over",
            "a claim released by a start",
            "a page cut alone",
            "a page placed alone",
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

// A worker with a claim and, once it has asked for something, the body it asked about.
struct Worker {
    claim: Claim,
    claimed_at: EpochMillis,
    // How often the page had been saved or claimed by then, its own claim among them.
    moves: usize,
    asked: Option<String>,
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
    served: Served,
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

    // One account of so many days, all written days ago, whose person turns Echoes on now.
    pub fn backlog(days: usize) -> World {
        let mut world = World::empty(1, days);
        world.store.save_account(EchoAccount::first(AccountId::new("John Doe")));
        for number in 0..days {
            world.write(number, &format!("Big task number{number}"));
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
            bodies: BTreeMap::new(),
            ended: BTreeMap::new(),
            outdated: BTreeSet::new(),
            cut: BTreeMap::new(),
            judgements: BTreeMap::new(),
            busiest_day: 0,
            moves: BTreeMap::new(),
            causes: BTreeMap::new(),
            served: Served::default(),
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
                self.save(name, number, body);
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
        self.save("John Doe", number, body);
        self.wait(9_000);

        self.serve();
        self.wait(180_000);
    }

    pub fn write(&mut self, number: usize, body: &str) {
        self.save("John Doe", number, body.to_owned());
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

    // Whether there was a page to claim. Its call is made, and nobody answers it.
    pub fn ask_in_vain(&mut self) -> bool {
        self.claim_next();
        let is_claimed = !self.workers.is_empty();
        self.work(None);
        self.work(Some(Refusal::NoAnswer));

        self.check();
        is_claimed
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

        let heard = account.hear(EchoesAnswer::new(is_on, answered_at)).unwrap();
        self.store.save_account(heard);
    }

    fn save(&mut self, name: &str, number: usize, body: String) {
        let account = AccountId::new(name);
        let key = (account.clone(), World::day(number));
        let document = HeldDocument::new(body.clone(), None, None, Source::Typed);

        let saved = match self.store.pages.get(&key).cloned() {
            Some(page) => {
                if page.is_claimed(self.now) && page.content().body() != BodyHash::new(&body) {
                    self.met.count("a page saved while claimed");
                }
                page.save(&document, self.now)
            }
            None => Some(EchoPage::first(account, key.1, &document, self.now)),
        };

        self.bodies.insert(key.clone(), body);
        if let Some(page) = saved {
            *self.moves.entry(key).or_default() += 1;
            self.store.save_page(page);
        }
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
            self.met.count("a claim released by a start");
            self.store.save_page(page.release(self.now));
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
            batch.reopen(
                account,
                Reopening::Outdated {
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
                let is_free = body.trim().is_empty() || worker.claim.page().is_segmented(&segment);
                let is_stored = self.cut.get(&key) == Some(&(body.clone(), segment));
                assert!(is_free || !is_stored, "a cut is paid for twice");
                worker.asked = Some(body);
                self.workers.push(worker);
            }
            return;
        };

        let is_unreadable = asked.starts_with("unreadable");
        if let Some(refusal) = refusal.or(is_unreadable.then_some(Refusal::Unusable)) {
            self.refuse(worker, &key, refusal);
            return;
        }

        if worker.claim.page().is_cut(&self.versions) {
            self.judge(worker, &key, &asked);
        } else {
            self.cut(worker, &key, &asked);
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
        let passages = self.passages(key, asked);
        let pointing: Vec<(AccountId, Day)> = self
            .store
            .find_days_pointing_at(&key.0, key.1)
            .into_iter()
            .map(|day| (key.0.clone(), day))
            .collect();
        let pages = pointing.iter().map(|key| self.store.pages[key].clone()).collect();

        let claim = self.reloaded(worker.claim, key);
        let body = BodyHash::new(asked);
        let Ok(batch) = claim.clone().cut(body, passages, pages, &self.versions, self.now) else {
            self.refused_late(key, worker.moves, worker.claimed_at);
            return;
        };
        assert_eq!(
            asked, self.bodies[key],
            "passages are stored from a body the page has no more"
        );
        let findable = self.store.findable(key);
        assert!(self.store.write(&batch));

        self.cut.insert(
            key.clone(),
            (asked.to_owned(), self.versions.segment().clone()),
        );
        if self.store.findable(key) != findable {
            let later = self.store.pages.keys().filter(|page| page.0 == key.0 && page.1 > key.1);
            let moved: Vec<(AccountId, Day)> = later.cloned().chain(pointing).collect();
            self.outdated.extend(moved.into_iter().filter(|page| self.ended.contains_key(page)));
        }
        if claim.work() == Work::Derive {
            self.workers.push(Worker {
                claim,
                asked: None,
                ..worker
            });
        }
    }

    fn judge(&mut self, worker: Worker, key: &(AccountId, Day), asked: &str) {
        let page: Vec<EmbeddedPassage> = self.store.passages[key]
            .rows
            .iter()
            .map(|passage| passage.clone().into_embedded(key.1))
            .collect();
        let newest = self.store.find_newest(&key.0, self.versions.embed());
        let rules = SelectionRules::SHIPPED;
        let selection = PageSelection::new(&page, &newest, &HashSet::new(), &rules, 0);
        let question = CuratorQuestion::new(&page, &newest, selection.pairings());
        let verdicts: Vec<Verdict> =
            (1..=10).map(|pairing| Verdict::new(pairing, true, 0.9, true)).collect();
        let curation = Curation::new(&selection, question.as_ref(), &verdicts);

        // First with the rows it asked with. Where one has moved the batch is refused whole, and it decides again.
        let stale = worker.claim.clone().judge(curation.clone(), &self.versions, self.now);
        if stale.is_ok_and(|batch| self.store.write(&batch)) {
            self.end_judged(key, asked);
            return;
        }

        self.met.count("a stale write refused");
        let claim = self.reloaded(worker.claim, key);
        match claim.judge(curation, &self.versions, self.now) {
            Ok(batch) => {
                assert!(self.store.write(&batch));
                self.end_judged(key, asked);
            }
            Err(_) => self.refused_late(key, worker.moves, worker.claimed_at),
        }
    }

    // Only a save, a lapse or another's claim makes an answer late, and the page is owed all the same.
    fn refused_late(&mut self, key: &(AccountId, Day), moves: usize, claimed_at: EpochMillis) {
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

        self.served.judged.push(self.number(key.1));
        self.end(key);
    }

    fn end(&mut self, key: &(AccountId, Day)) {
        self.ended.insert(key.clone(), self.bodies[key].clone());
        self.outdated.remove(key);
    }

    fn passages(&self, key: &(AccountId, Day), body: &str) -> PagePassages {
        let stored = self.store.passages.get(key).map_or(vec![], |placed| placed.rows.clone());
        let atoms = Atoms::new(body);
        let units = match atoms.settled() {
            Some(units) => units,
            None => {
                let is_joined = self.versions.segment().as_str() == "joined";
                let last = if is_joined {
                    1
                } else {
                    atoms.passages().len() as i64
                };
                let starts: Vec<i64> = (1..=last).collect();
                atoms.units(&starts).unwrap().into_passages()
            }
        };

        let reconciled = ReconciledPassages::new(&stored, units, self.versions.embed());
        let embeddings: Vec<Embedding> =
            reconciled.unplaced().into_iter().map(World::embedding).collect();
        reconciled.place(embeddings).unwrap()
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
        for account in self.store.accounts.values() {
            let id = account.account();
            let pages = self.store.pages.values().filter(|page| page.account() == id);
            let claimed = pages.filter(|page| page.is_claimed(self.now)).count();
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
