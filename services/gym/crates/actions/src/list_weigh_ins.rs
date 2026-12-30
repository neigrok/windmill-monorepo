use binding::door::read_account::ReadAccount;
use product_gym::body::WeighIn;
use product_gym::time::Day;

use crate::errors::ReadFailure;
use crate::reads::ReadAction;

// What the person weighed, oldest first, from one day to another with both of them.
pub struct ListWeighInsAction {
    from: Option<Day>,
    to: Option<Day>,
}

impl ListWeighInsAction {
    pub fn new(from: Option<Day>, to: Option<Day>) -> Self {
        Self { from, to }
    }
}

impl ReadAction for ListWeighInsAction {
    type Answer = Vec<WeighIn>;

    fn closes_stale(&self) -> bool {
        false
    }

    fn reads_whole_log(&self) -> bool {
        false
    }

    async fn read<A: ReadAccount>(&self, account: &mut A) -> Result<Vec<WeighIn>, ReadFailure> {
        let mut weigh_ins: Vec<WeighIn> = account.find_all().await?;
        weigh_ins.retain(|weigh_in| {
            self.from.is_none_or(|from| from <= weigh_in.day())
                && self.to.is_none_or(|to| weigh_in.day() <= to)
        });
        weigh_ins.sort_by_key(WeighIn::day);
        Ok(weigh_ins)
    }
}
