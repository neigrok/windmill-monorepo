use std::sync::Arc;
use std::time::Duration;

use service_mcp::arguments::Arguments;
use service_mcp::tools::{
    CallRefusal, Caller, Catalogue, CatalogueError, ToolAnswer, ToolRefusal, Tools,
};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::task_local;
use tokio::time::timeout;

task_local! {
    static PLACE: Arc<ToolPlace>;
}

// A tool call's place in its line, kept by the call and by its work on the engine's threads, whichever ends last.
pub(crate) struct ToolPlace {
    _permit: OwnedSemaphorePermit,
}

impl ToolPlace {
    // The place of the tool call this task serves, none where it serves an app or the platform.
    pub(crate) fn held() -> Option<Arc<ToolPlace>> {
        PLACE.try_with(Arc::clone).ok()
    }
}

// One line in front of every call of a product's tools, reads and edits alike, as each may hold much of the memory.
pub struct ToolLine<T: Tools> {
    tools: T,
    catalogue: Catalogue<T::Tool>,
    places: Arc<Semaphore>,
}

impl<T: Tools> ToolLine<T> {
    // How long a call waits for its turn, which costs an agent less than reading a refusal and sending the call again.
    pub const PATIENCE: Duration = Duration::from_secs(10);

    // `at_once` calls run together, whatever accounts they are of: as many as the product's fullest answers leave room for.
    pub fn new(tools: T, at_once: usize) -> Result<ToolLine<T>, CatalogueError> {
        let catalogue = tools.catalogue()?;

        Ok(ToolLine {
            tools,
            catalogue,
            places: Arc::new(Semaphore::new(at_once)),
        })
    }
}

impl<T: Tools<Tool: PartialEq>> Tools for ToolLine<T> {
    type Tool = T::Tool;

    fn catalogue(&self) -> Result<Catalogue<T::Tool>, CatalogueError> {
        Ok(self.catalogue.clone())
    }

    // The next waits its turn in the order they came, begun in nothing; one whose caller leaves gives its turn up.
    async fn call(
        &self,
        tool: T::Tool,
        arguments: &Arguments<'_>,
        caller: &Caller,
    ) -> Result<ToolAnswer, ToolRefusal> {
        let Some(declared) = self.catalogue.tools().iter().find(|one| one.tool() == tool) else {
            unreachable!("a call is of a tool its catalogue declares");
        };

        let turn = timeout(Self::PATIENCE, Arc::clone(&self.places).acquire_owned()).await;
        let Ok(Ok(permit)) = turn else {
            return Err(CallRefusal::Busy.named(declared.public_name()));
        };

        let place = Arc::new(ToolPlace { _permit: permit });
        PLACE.scope(place, self.tools.call(tool, arguments, caller)).await
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroUsize;

    use serde_json::json;
    use service_mcp::sessions::{CredentialKey, Holder};
    use service_mcp::tools::{AgentName, DeclaredTool, Effect, ServerCard};
    use sync_core::id::AccountId;
    use sync_http::allowance::Allowance;
    use sync_server::threads::EngineThreads;
    use tokio::sync::watch;
    use tokio::task::JoinHandle;
    use tokio::time::{Instant, pause, resume, sleep};

    use super::*;
    use crate::engine::turns::AccountTurns;

    // Four tools whose every call notes that it began and ends once the gate lets it through, on `turns` where there are any.
    struct GatedGarden {
        turns: Option<AccountTurns>,
        began: watch::Sender<Vec<&'static str>>,
        gate: Arc<Semaphore>,
    }

    impl Tools for GatedGarden {
        type Tool = &'static str;

        fn catalogue(&self) -> Result<Catalogue<&'static str>, CatalogueError> {
            let card = ServerCard::new("windmill-garden", "1.0.0", "Water a bed when it is dry.");
            let tools = ["list_beds", "find_beds", "plant_bed", "water_bed"].map(|name| {
                let entry =
                    json!({"name": format!("garden_{name}"), "inputSchema": {"type": "object"}});
                DeclaredTool::new(name, name, "garden:write", entry)
            });

            Catalogue::new(card, vec!["garden:write"], tools.to_vec(), vec![])
        }

        async fn call(
            &self,
            tool: &'static str,
            _arguments: &Arguments<'_>,
            caller: &Caller,
        ) -> Result<ToolAnswer, ToolRefusal> {
            let began = self.began.clone();
            let gate = Arc::clone(&self.gate);
            let work = async move {
                began.send_modify(|began| began.push(tool));
                gate.acquire().await.unwrap().forget();
            };
            match &self.turns {
                Some(turns) => turns.run(caller.account(), work).await.unwrap(),
                None => work.await,
            }

            let effect = match tool {
                "plant_bed" | "water_bed" => Effect::Change {
                    shown_by: "garden_list_beds",
                },
                _ => Effect::Read,
            };
            Ok(ToolAnswer::new(json!({}), effect))
        }
    }

    fn line_of_two(turns: Option<AccountTurns>) -> Arc<ToolLine<GatedGarden>> {
        let garden = GatedGarden {
            turns,
            began: watch::Sender::default(),
            gate: Arc::new(Semaphore::new(0)),
        };
        Arc::new(ToolLine::new(garden, 2).unwrap())
    }

    // A call as its client sends it: what it is refused by, none where it is answered, and how long it took.
    fn sent(
        line: &Arc<ToolLine<GatedGarden>>,
        tool: &'static str,
    ) -> JoinHandle<(Option<ToolRefusal>, Duration)> {
        let line = Arc::clone(line);
        tokio::spawn(async move {
            let holder = Holder::new(
                AccountId::new("john-doe").unwrap(),
                CredentialKey::new("john-doe-key"),
            );
            let caller = Caller::new(holder, AgentName::new("Big laptop"), vec![]);
            let nothing = json!({});
            let arguments = Arguments::new(&nothing).unwrap();

            let asked = Instant::now();
            let calling = line.call(tool, &arguments, &caller);
            let answered = timeout(Duration::from_secs(60), calling).await.unwrap();
            (answered.err(), asked.elapsed())
        })
    }

    #[tokio::test(start_paused = true)]
    async fn two_calls_run_at_once_and_the_next_begin_in_the_order_they_came_edits_as_reads() {
        let line = line_of_two(None);
        let calls = [
            sent(&line, "plant_bed"),
            sent(&line, "list_beds"),
            sent(&line, "water_bed"),
            sent(&line, "find_beds"),
        ];

        let mut began = Vec::new();
        for let_through in [0, 1, 1] {
            line.tools.gate.add_permits(let_through);
            sleep(Duration::from_secs(1)).await;
            began.push(line.tools.began.borrow().clone());
        }
        line.tools.gate.add_permits(2);
        let mut ended = Vec::new();
        for call in calls {
            ended.push(call.await.unwrap());
        }

        let all = ["plant_bed", "list_beds", "water_bed", "find_beds"];
        assert_eq!(began, [&all[..2], &all[..3], &all[..]]);
        let seconds = [1, 2, 3, 3].map(|seconds| (None, Duration::from_secs(seconds)));
        assert_eq!(ended, seconds);
    }

    #[tokio::test(start_paused = true)]
    async fn a_call_that_waited_ten_seconds_is_told_it_did_not_begin_and_one_that_left_holds_no_one_up()
     {
        let line = line_of_two(None);
        let _running = [sent(&line, "list_beds"), sent(&line, "plant_bed")];
        sleep(Duration::from_secs(1)).await;
        let late = sent(&line, "water_bed");
        sleep(Duration::from_secs(1)).await;
        let left = sent(&line, "plant_bed");
        let next = sent(&line, "find_beds");
        sleep(Duration::from_secs(1)).await;

        left.abort();
        let (refused, waited) = late.await.unwrap();
        line.tools.gate.add_permits(1);
        sleep(Duration::from_millis(100)).await;
        let began = line.tools.began.borrow().clone();

        line.tools.gate.add_permits(2);
        let (next_refused, _) = next.await.unwrap();

        let refused = refused.unwrap();
        assert_eq!(
            (refused.sentence(), refused.outcome(), waited),
            (
                "garden_water_bed: the tools are busy, so this call did not begin and wrote nothing. Send the same \
                 call again.",
                "busy",
                Duration::from_secs(10)
            )
        );
        assert_eq!(began, ["list_beds", "plant_bed", "find_beds"]);
        assert_eq!(next_refused, None);
    }

    #[tokio::test]
    async fn a_call_whose_caller_hung_up_keeps_its_place_until_its_work_on_the_engines_threads_ends()
     {
        let threads = Arc::new(EngineThreads::new(NonZeroUsize::new(4).unwrap()).unwrap());
        let allowance = Arc::new(Allowance::new(Allowance::CLIENT_HELD, 4));
        let line = line_of_two(Some(AccountTurns::new(threads, allowance)));

        let hung_up = [sent(&line, "plant_bed"), sent(&line, "water_bed")];
        let mut began = line.tools.began.subscribe();
        began.wait_for(|began| began.len() == 2).await.unwrap();
        for call in hung_up {
            call.abort();
            assert!(call.await.unwrap_err().is_cancelled());
        }

        // Time that stands still passes the patience at once, while the works wait on threads of their own.
        pause();
        let (while_they_run, _) = sent(&line, "list_beds").await.unwrap();
        resume();
        line.tools.gate.add_permits(3);
        let (once_they_ended, _) = sent(&line, "list_beds").await.unwrap();

        let outcomes =
            [while_they_run, once_they_ended].map(|told| told.map(|told| told.outcome()));
        assert_eq!(outcomes, [Some("busy"), None]);
    }
}
