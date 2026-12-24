use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use actions::derive_echoes::Passed;
use actions::errors::ActionFailure;
use tokio::sync::Mutex;
use tokio::task::JoinHandle;
use tokio::time::sleep;
use tokio_util::sync::CancellationToken;

use crate::journals::{Journals, Worker};

// What happens next, drawn from a seed.
struct Draw(u64);

impl Draw {
    fn below(&mut self, end: u64) -> u64 {
        let next = self.0.wrapping_mul(6_364_136_223_846_793_005);
        self.0 = next.wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % end
    }

    fn one_of<T: Copy>(&mut self, all: &[T]) -> T {
        all[self.below(all.len() as u64) as usize]
    }
}

// What stands on a page, and every word it held since it was begun.
#[derive(Default)]
struct Page {
    body: String,
    said: BTreeSet<String>,
}

impl Page {
    fn words(body: &str) -> BTreeSet<String> {
        let words = body.split([' ', '.']).filter(|word| word.starts_with("word"));
        words.map(str::to_owned).collect()
    }

    fn taken_out(&self) -> BTreeSet<String> {
        &self.said - &Page::words(&self.body)
    }
}

// The pages two people write, take words out of and delete. No word is written twice.
struct Diaries {
    draw: Draw,
    pages: BTreeMap<(&'static str, &'static str), Page>,
    word_count: u64,
}

impl Diaries {
    fn new(seed: u64) -> Diaries {
        Diaries {
            draw: Draw(seed),
            pages: BTreeMap::new(),
            word_count: 0,
        }
    }

    // Now and then the first sentence that stood stays.
    async fn write(&mut self, journals: &Journals<'_>, account: &'static str, day: &'static str) {
        let page = self.pages.entry((account, day)).or_default();
        let stood = page.body.clone();
        self.word_count += 2;
        let first = match stood.split_once('.') {
            Some((kept, _)) if self.draw.below(3) == 0 => kept.to_owned(),
            Some(_) | None => format!("word{:05} played", self.word_count),
        };
        let instrument = self.draw.one_of(&["cello", "piano", "tuba"]);
        page.body = format!(
            "{first}. word{:05} heard a {instrument}.",
            self.word_count + 1
        );
        page.said.extend(Page::words(&page.body));

        journals.save(account, &[(day, &stood, &page.body)]).await;
    }

    // Every word the deleted page ever held.
    async fn delete(
        &mut self,
        journals: &Journals<'_>,
        account: &'static str,
        day: &'static str,
    ) -> BTreeSet<String> {
        let Some(page) = self.pages.remove(&(account, day)) else {
            return BTreeSet::new();
        };

        journals.save(account, &[(day, &page.body, "")]).await;
        page.said
    }

    fn taken_out(&self, account: &str) -> BTreeSet<String> {
        let pages = self.pages.iter().filter(|((of, _), _)| *of == account);
        pages.flat_map(|(_, page)| page.taken_out()).collect()
    }
}

// Works as the service does until it is aborted, which may be at any step.
fn start(worker: Arc<Mutex<Worker>>) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut worker = worker.lock().await;
        let stop = CancellationToken::new();
        loop {
            match worker.run(&stop).await {
                Ok(Passed::Derived { .. } | Passed::Reopened { .. }) => {}
                Ok(
                    Passed::Idle
                    | Passed::Paused { .. }
                    | Passed::NoEmbedder
                    | Passed::EmbedderMoving,
                )
                | Err(ActionFailure::Contended { .. }) => sleep(Duration::from_millis(1)).await,
                Err(failure) => panic!("{failure}"),
            }
        }
    })
}

async fn assert_nowhere(journals: &Journals<'_>, words: &BTreeSet<String>, schemas: &[&str]) {
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let mut holding = journals.tables_holding(&words).await;
    holding.retain(|table| schemas.iter().any(|schema| table.starts_with(schema)));
    assert_eq!(holding, [""; 0]);
}

// A deleted word goes from every table, and one that is taken out goes from Echoes' own once its person said no.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn words_that_went_are_in_no_table_whatever_comes_between_them_and_the_worker() {
    for seed in 1..=3 {
        Journals::with(&format!("stress_{seed}"), async |journals| {
            let people = ["Jane", "John"];
            let days = ["2026-01-01", "2026-03-01", "2026-05-01", "2026-09-30"];
            let everywhere = ["journal.", "sync."];
            let mut diaries = Diaries::new(seed);
            let mut deleted = BTreeSet::new();
            let mut taken_out = BTreeSet::new();
            let mut is_on = BTreeMap::from(people.map(|account| (account, true)));

            for account in people {
                journals.answer(account, true).await;
            }
            journals.services.answer_unevenly();
            let mut worker = start(Arc::clone(&journals.worker));

            for step in 1..=150 {
                let account = diaries.draw.one_of(&people);
                let day = diaries.draw.one_of(&days);
                match diaries.draw.below(20) {
                    0..=8 => diaries.write(journals, account, day).await,
                    9..=12 => deleted.extend(diaries.delete(journals, account, day).await),
                    13 | 14 => {
                        journals.wait_seconds(1);
                        let answer = !is_on[account];
                        tokio::join!(
                            journals.answer(account, answer),
                            diaries.write(journals, account, day)
                        );
                        is_on.insert(account, answer);
                    }
                    15 | 16 => {
                        worker.abort();
                        assert!(worker.await.unwrap_err().is_cancelled());
                        journals.restart();
                        worker = start(Arc::clone(&journals.worker));
                    }
                    17 => {
                        let codes = ["declined", "provider_failed", "no_answer", "rate_limited"];
                        journals.services.refuse_next(&[diaries.draw.one_of(&codes)]);
                    }
                    18 => journals.wait_seconds(3_600 * diaries.draw.below(30)),
                    19 => sleep(Duration::from_millis(diaries.draw.below(20))).await,
                    20.. => unreachable!("the draw is below 20"),
                }
                journals.wait_seconds(diaries.draw.below(90));

                for account in people {
                    if !is_on[account] {
                        taken_out.extend(diaries.taken_out(account));
                    }
                }
                if step % 5 == 0 {
                    assert_nowhere(journals, &deleted, &everywhere).await;
                    assert_nowhere(journals, &taken_out, &["journal."]).await;
                }
            }

            // Jane goes while a page of hers may be at work.
            diaries.write(journals, "Jane", "2026-09-30").await;
            journals.wait_seconds(60);
            sleep(Duration::from_millis(diaries.draw.below(12))).await;
            journals.erase("Jane").await;
            worker.abort();
            assert!(worker.await.unwrap_err().is_cancelled());
            journals.restart();

            journals.answer("John", true).await;
            for _ in 0..30 {
                journals.wait_seconds(8 * 3_600);
                journals.work().await;
            }

            let hers = diaries.pages.iter().filter(|((account, _), _)| *account == "Jane");
            let hers: BTreeSet<String> = hers.flat_map(|(_, page)| page.said.clone()).collect();
            let unsettled = journals.pages().await;
            let unsettled = unsettled.iter().filter(|page| page.contains(" due "));
            assert_nowhere(journals, &hers, &everywhere).await;
            assert_nowhere(journals, &diaries.taken_out("John"), &["journal."]).await;
            assert_eq!(unsettled.collect::<Vec<_>>(), [""; 0]);
        })
        .await;
    }
}
