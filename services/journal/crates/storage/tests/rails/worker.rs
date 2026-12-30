use std::collections::HashSet;

use echoes::batch::EchoBatch;
use echoes::derivation::Claim;
use echoes::echo_account::{EchoAccount, EchoesAnswer};
use echoes::ids::AccountId;
use echoes::page_cut::PageCut;
use echoes::passages::Atoms;
use echoes::ports::{
    BatchWriter, EchoAccountRepository, EchoPageRepository, EchoRepository, PassageRepository,
};
use echoes::reconcile::ReconciledPassages;
use echoes::retrieval::{EmbeddedPassage, Embedding};
use echoes::rules::SelectionRules;
use echoes::selection::PageSelection;
use echoes::signals::{EchoSignal, Reaction};
use echoes::verdicts::{Curation, CuratorQuestion, Verdict};
use echoes::versions::{EmbedVersion, PipelineVersions};
use echoes::work::Work;
use product_journal::clock::EpochMillis;
use product_journal::day::Day;
use sqlx::PgPool;
use storage::echo_tables::PgEchoTables;

// The worker in small: every step is decided by the domain and written by the one writer, and its curator keeps every pair.
pub struct Worker<'p> {
    pool: &'p PgPool,
    tables: PgEchoTables,
    versions: PipelineVersions,
}

impl<'p> Worker<'p> {
    pub fn new(pool: &'p PgPool) -> Self {
        Self {
            pool,
            tables: PgEchoTables::new(),
            versions: PipelineVersions::served(
                EmbedVersion::new("embed"),
                &SelectionRules::SHIPPED,
            ),
        }
    }

    pub async fn write(&self, batch: &EchoBatch) {
        let mut transaction = self.pool.begin().await.unwrap();
        self.tables.write(&mut *transaction, batch).await.unwrap();
        transaction.commit().await.unwrap();
    }

    // The person's answer, each later than the one before.
    pub async fn answer(&self, account: &str, is_on: bool) {
        let account = AccountId::new(account);
        let mut connection = self.pool.acquire().await.unwrap();
        let held = self.tables.find_account(&mut *connection, &account).await.unwrap();
        let held = held.unwrap_or_else(|| EchoAccount::first(account));

        let answered_at = held.answer().map_or(1, |answer| answer.answered_at().millis() + 1);
        let answer = EchoesAnswer::new(is_on, EpochMillis::new(answered_at));
        let mut batch = EchoBatch::new();
        batch.save_account(held.hear(answer).unwrap());
        self.write(&batch).await;
    }

    // The page cut into its sentences and judged, once its quiet is over.
    pub async fn derive(&self, account: &str, day: &str, words: &str) {
        let account = AccountId::new(account);
        let day = Day::new(day).unwrap();
        let mut connection = self.pool.acquire().await.unwrap();

        let held = self.tables.find_account(&mut *connection, &account).await.unwrap().unwrap();
        let page = self.tables.find_page(&mut *connection, &account, day).await.unwrap().unwrap();
        let now = page.ready_at().unwrap();
        let claim = Claim::new(&held, &page, Work::Derive, now).unwrap();
        self.write(&claim.begin()).await;

        let held = self.tables.find_account(&mut *connection, &account).await.unwrap().unwrap();
        let page = self.tables.find_page(&mut *connection, &account, day).await.unwrap().unwrap();
        let stored = self.tables.find_passages(&mut *connection, &account, day).await.unwrap();
        let pointing = self.tables.find_days_pointing_at(&mut *connection, &account, day, 20).await;
        let pointing =
            self.tables.find_pages(&mut *connection, &account, &pointing.unwrap()).await.unwrap();
        let sentences = Atoms::new(words);
        let starts: Vec<i64> = (1..).take(sentences.numbered().lines().count()).collect();
        let cut = PageCut::paid(&sentences, &starts).unwrap();
        let fresh = cut.passages().to_vec();
        let reconciled = ReconciledPassages::new(&stored, fresh, self.versions.embed());
        let vectors = reconciled.unplaced().into_iter().map(Self::vector).collect();
        let passages = reconciled.place(vectors).unwrap();
        let claim = claim.reloaded(held, page);
        let cut_page = claim.clone().cut(&cut, passages, pointing, &self.versions, now);
        self.write(&cut_page.unwrap()).await;

        let curation = self.curation(&account, day, &[0.75; 10]).await;
        let held = self.tables.find_account(&mut *connection, &account).await.unwrap().unwrap();
        let page = self.tables.find_page(&mut *connection, &account, day).await.unwrap().unwrap();
        let judged = claim.reloaded(held, page).judge(curation, true, &self.versions, now);
        self.write(&judged.unwrap()).await;
    }

    // What is left of the page's echoes once the curator has said how strongly each pair of its question holds together.
    pub async fn curation(&self, account: &AccountId, day: Day, relations: &[f64]) -> Curation {
        let mut connection = self.pool.acquire().await.unwrap();
        let embed = self.versions.embed();
        let newest = self.tables.find_newest(&mut *connection, account, embed, 100).await.unwrap();
        let own: Vec<EmbeddedPassage> =
            newest.iter().filter(|passage| passage.day() == day).cloned().collect();

        let rules = SelectionRules::SHIPPED;
        let selection = PageSelection::new(&own, &newest, &HashSet::new(), &rules, 0);
        let question = CuratorQuestion::new(&own, &newest, selection.pairings());
        let verdicts: Vec<Verdict> = (1..)
            .zip(relations)
            .map(|(pairing, relation)| Verdict::new(pairing, true, *relation, true))
            .collect();
        Curation::new(&selection, question.as_ref(), &verdicts)
    }

    // Every echo of the page waved away.
    pub async fn wave_away(&self, account: &str, day: &str) {
        let account = AccountId::new(account);
        let day = Day::new(day).unwrap();
        let mut connection = self.pool.acquire().await.unwrap();
        let echoes =
            self.tables.find_echoes(&mut *connection, &account, day..=day, 10).await.unwrap();

        let mut batch = EchoBatch::new();
        for echo in echoes {
            batch.add_signal(&account, EchoSignal::new(echo, Reaction::NotUseful));
        }
        self.write(&batch).await;
    }

    // How often each letter stands in the text: the more letters two share, the closer they lie.
    pub fn vector(text: &str) -> Embedding {
        let mut components = vec![0.0; 26];
        for letter in text.bytes().filter(u8::is_ascii_lowercase) {
            components[usize::from(letter - b'a')] += 1.0;
        }

        Embedding::new(components).unwrap()
    }
}
