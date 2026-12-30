use binding::door::read_account::ReadAccount;
use product_gym::movement::Movement;

use crate::errors::ReadFailure;
use crate::reads::ReadAction;

// Every movement a set may name.
pub struct ListMovementsAction;

impl ReadAction for ListMovementsAction {
    type Answer = Vec<Movement>;

    fn closes_stale(&self) -> bool {
        false
    }

    fn reads_whole_log(&self) -> bool {
        false
    }

    async fn read<A: ReadAccount>(&self, account: &mut A) -> Result<Vec<Movement>, ReadFailure> {
        let movements = account.find_movements().await?;
        Ok(movements.all())
    }
}
