use binding::door::read_account::ReadAccount;
use product_gym::reads::history::PageCursor;
use product_gym::reads::log::LogPage;

use crate::errors::ReadFailure;
use crate::reads::ReadAction;

// A page of the log, newest first.
pub struct ListWorkoutsAction {
    cursor: Option<PageCursor>,
    count: usize,
}

impl ListWorkoutsAction {
    pub fn new(cursor: Option<PageCursor>, count: usize) -> Self {
        Self { cursor, count }
    }
}

impl ReadAction for ListWorkoutsAction {
    type Answer = LogPage;

    fn closes_stale(&self) -> bool {
        true
    }

    fn reads_whole_log(&self) -> bool {
        true
    }

    async fn read<A: ReadAccount>(&self, account: &mut A) -> Result<LogPage, ReadFailure> {
        let found = account.find_page(self.cursor.as_ref(), self.count + 1).await?;

        let log = account.find_log().await?;
        let movements = account.find_movements().await?;

        Ok(LogPage::new(&found, self.count, log, &movements))
    }
}
