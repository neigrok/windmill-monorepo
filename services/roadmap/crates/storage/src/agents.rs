use product_roadmap::PRODUCT;
use product_roadmap::agents::agent::{AccountAgents, Agent, SentAgent, ServedKinds};
use product_roadmap::ids::{AccountId, AgentId, FolderId, Version};
use product_roadmap::repositories::AgentRepository;
use product_roadmap::time::EpochMillis;
use product_roadmap::values::AgentLabel;
use sqlx::postgres::PgRow;
use sqlx::{PgConnection, Row};
use sync_postgres::errors::{UnreadColumn, store_fault};
use sync_postgres::store::PgHandle;
use sync_server::errors::StoreFault;

// `roadmap.agents`: who asks for steps, one row per agent of an account, every write at a new version of one sequence.
#[derive(Default)]
pub struct PgAgents;

impl PgAgents {
    pub fn new() -> PgAgents {
        PgAgents
    }

    pub fn stored_agent(row: &PgRow) -> Result<Agent, StoreFault> {
        let owner: String = row.try_get("owner").map_err(store_fault)?;
        let id: String = row.try_get("id").map_err(store_fault)?;
        let name: String = row.try_get("name").map_err(store_fault)?;
        let folder: String = row.try_get("folder").map_err(store_fault)?;
        let kinds: Vec<String> = row.try_get("kinds").map_err(store_fault)?;
        let running_since: i64 = row.try_get("running_since").map_err(store_fault)?;
        let lease_ends_at: i64 = row.try_get("lease_ends_at").map_err(store_fault)?;
        let version: i64 = row.try_get("version").map_err(store_fault)?;

        let id = AgentId::new(&id)
            .map_err(|_| UnreadColumn::new(PRODUCT, "roadmap.agents.id", id.as_bytes()))?;
        let name = AgentLabel::new(&name)
            .map_err(|_| UnreadColumn::new(PRODUCT, "roadmap.agents.name", name.as_bytes()))?;
        let folder = FolderId::new(&folder)
            .map_err(|_| UnreadColumn::quoted(PRODUCT, "roadmap.agents.folder", &folder))?;
        let kind_names: Vec<&str> = kinds.iter().map(String::as_str).collect();
        let served = ServedKinds::new(folder, &kind_names).map_err(|_| {
            UnreadColumn::new(PRODUCT, "roadmap.agents.kinds", kinds.concat().as_bytes())
        })?;

        Ok(Agent::stored(
            AccountId::new(&owner),
            SentAgent::new(id, name, served),
            EpochMillis::new(running_since.cast_unsigned()),
            EpochMillis::new(lease_ends_at.cast_unsigned()),
            Version::new(version.cast_unsigned()),
        ))
    }

    // The agent as it is now, if the store holds it as it was loaded, or has the place a new one needs; else false.
    pub async fn save(
        &self,
        connection: &mut PgConnection,
        agent: &Agent,
    ) -> Result<bool, StoreFault> {
        let (statement, bound) = match agent.version() {
            Some(loaded) => (
                "update roadmap.agents
                 set name = $3, folder = $4, kinds = $5, running_since = $6, lease_ends_at = $7,
                   version = nextval('roadmap.agent_versions')
                 where owner = $1 and id = $2 and version = $8",
                loaded.value().cast_signed(),
            ),
            None => (
                "insert into roadmap.agents (owner, id, name, folder, kinds, running_since, lease_ends_at, version)
                 select $1, $2, $3, $4, $5, $6, $7, nextval('roadmap.agent_versions')
                 where (select count(*) from roadmap.agents where owner = $1) < $8
                 on conflict (owner, id) do nothing",
                AccountAgents::MOST as i64,
            ),
        };

        let saved = sqlx::query(statement)
            .bind(agent.owner().as_str())
            .bind(agent.id().as_str())
            .bind(agent.name().as_str())
            .bind(agent.served().folder().text())
            .bind(agent.served().names())
            .bind(agent.running_since().millis().cast_signed())
            .bind(agent.lease_ends_at().millis().cast_signed())
            .bind(bound)
            .execute(connection)
            .await
            .map_err(store_fault)?;

        Ok(saved.rows_affected() == 1)
    }

    // The agent deleted with what it took, if the store still holds it at the version it was loaded at; else false.
    pub async fn delete(
        &self,
        connection: &mut PgConnection,
        agent: &Agent,
    ) -> Result<bool, StoreFault> {
        let deleted =
            sqlx::query("delete from roadmap.agents where owner = $1 and id = $2 and version = $3")
                .bind(agent.owner().as_str())
                .bind(agent.id().as_str())
                .bind(agent.version().map(|loaded| loaded.value().cast_signed()))
                .execute(connection)
                .await
                .map_err(store_fault)?;

        Ok(deleted.rows_affected() == 1)
    }

    // The accounts' agents deleted, and with them what they took.
    pub async fn erase(
        &self,
        connection: &mut PgConnection,
        owners: &[&AccountId],
    ) -> Result<(), StoreFault> {
        if owners.is_empty() {
            return Ok(());
        }

        let owners: Vec<&str> = owners.iter().map(|owner| owner.as_str()).collect();

        sqlx::query("delete from roadmap.agents where owner = any($1::text[])")
            .bind(owners)
            .execute(connection)
            .await
            .map_err(store_fault)?;

        Ok(())
    }
}

impl<H: PgHandle> AgentRepository<H> for PgAgents {
    type Fault = StoreFault;

    async fn find_by_owner(
        &self,
        handle: &mut H,
        owner: &AccountId,
    ) -> Result<Vec<Agent>, StoreFault> {
        let found = sqlx::query("select * from roadmap.agents where owner = $1 order by id")
            .bind(owner.as_str())
            .fetch_all(handle.connection())
            .await
            .map_err(store_fault)?;

        found.iter().map(PgAgents::stored_agent).collect()
    }
}
