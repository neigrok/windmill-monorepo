use product_roadmap::PRODUCT;
use product_roadmap::agents::assignments::Assignment;
use product_roadmap::ids::{AccountId, AgentId, StepId, TreeId, Version};
use product_roadmap::records::Parent;
use product_roadmap::repositories::AssignmentRepository;
use product_roadmap::time::EpochMillis;
use sqlx::postgres::PgRow;
use sqlx::{PgConnection, Row};
use sync_postgres::errors::{UnreadColumn, store_fault};
use sync_postgres::store::PgHandle;
use sync_server::errors::StoreFault;

// `roadmap.assignments`: which agent took which step, one row per step, inserted at a version and never changed.
#[derive(Default)]
pub struct PgAssignments;

impl PgAssignments {
    pub fn new() -> PgAssignments {
        PgAssignments
    }

    pub fn stored_assignment(row: &PgRow) -> Result<Assignment, StoreFault> {
        let tree: String = row.try_get("tree").map_err(store_fault)?;
        let step: String = row.try_get("step").map_err(store_fault)?;
        let owner: String = row.try_get("owner").map_err(store_fault)?;
        let agent: String = row.try_get("agent").map_err(store_fault)?;
        let taken_at: i64 = row.try_get("taken_at").map_err(store_fault)?;
        let version: i64 = row.try_get("version").map_err(store_fault)?;

        let tree = TreeId::new(&tree)
            .map_err(|_| UnreadColumn::quoted(PRODUCT, "roadmap.assignments.tree", &tree))?;
        let step = StepId::new(&step)
            .map_err(|_| UnreadColumn::new(PRODUCT, "roadmap.assignments.step", step.as_bytes()))?;
        let agent = AgentId::new(&agent).map_err(|_| {
            UnreadColumn::new(PRODUCT, "roadmap.assignments.agent", agent.as_bytes())
        })?;

        let assignment = Assignment::new(
            AccountId::new(&owner),
            agent,
            Parent::new(tree, step),
            EpochMillis::new(taken_at.cast_unsigned()),
        );
        Ok(assignment.with_version(Version::new(version.cast_unsigned())))
    }

    // The step taken, if no agent has it; else false. The agent is stored before it.
    pub async fn insert(
        &self,
        connection: &mut PgConnection,
        assignment: &Assignment,
    ) -> Result<bool, StoreFault> {
        let inserted = sqlx::query(
            "insert into roadmap.assignments (owner, tree, step, agent, taken_at, version)
             values ($1, $2, $3, $4, $5, nextval('roadmap.assignment_versions'))
             on conflict (owner, tree, step) do nothing",
        )
        .bind(assignment.owner().as_str())
        .bind(assignment.place().tree().text())
        .bind(assignment.place().step().as_str())
        .bind(assignment.agent().as_str())
        .bind(assignment.taken_at().millis().cast_signed())
        .execute(connection)
        .await
        .map_err(store_fault)?;

        Ok(inserted.rows_affected() == 1)
    }

    // The assignment's row deleted, if the store still holds the one that was loaded; false where it does not.
    pub async fn delete(
        &self,
        connection: &mut PgConnection,
        assignment: &Assignment,
    ) -> Result<bool, StoreFault> {
        let deleted = sqlx::query(
            "delete from roadmap.assignments
             where owner = $1 and tree = $2 and step = $3 and version = $4",
        )
        .bind(assignment.owner().as_str())
        .bind(assignment.place().tree().text())
        .bind(assignment.place().step().as_str())
        .bind(assignment.version().map(|loaded| loaded.value().cast_signed()))
        .execute(connection)
        .await
        .map_err(store_fault)?;

        Ok(deleted.rows_affected() == 1)
    }

    // Each tree's rows deleted, every row locked first in the steps' order, as a save takes its own.
    pub async fn purge(
        &self,
        connection: &mut PgConnection,
        trees: &[TreeId],
    ) -> Result<(), StoreFault> {
        let trees: Vec<String> = trees.iter().map(|tree| tree.text()).collect();

        sqlx::query(
            "select step from roadmap.assignments where tree = any($1::text[]) order by tree, step for update",
        )
        .bind(&trees)
        .execute(&mut *connection)
        .await
        .map_err(store_fault)?;

        sqlx::query("delete from roadmap.assignments where tree = any($1::text[])")
            .bind(trees)
            .execute(connection)
            .await
            .map_err(store_fault)?;

        Ok(())
    }
}

impl<H: PgHandle> AssignmentRepository<H> for PgAssignments {
    type Fault = StoreFault;

    async fn find_by_owner(
        &self,
        handle: &mut H,
        owner: &AccountId,
    ) -> Result<Vec<Assignment>, StoreFault> {
        let found =
            sqlx::query("select * from roadmap.assignments where owner = $1 order by tree, step")
                .bind(owner.as_str())
                .fetch_all(handle.connection())
                .await
                .map_err(store_fault)?;

        found.iter().map(PgAssignments::stored_assignment).collect()
    }
}
