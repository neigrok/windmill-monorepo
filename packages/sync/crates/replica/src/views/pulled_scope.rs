use sync_core::jcs::Canonical;
use sync_core::json::{Json, ObjectBuilder};
use sync_core::number::Number;

// How much of a scope its replica received: what tells a product whether an empty scope is empty, and through which of the server's writes the rows it reads are whole.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PulledScope {
    is_first_complete: bool,
    epoch: Option<Box<str>>,
    clean_seq: Option<u64>,
}

impl PulledScope {
    pub fn new(is_first_complete: bool, epoch: Option<&str>, clean_seq: Option<u64>) -> Self {
        Self {
            is_first_complete,
            epoch: epoch.map(Box::from),
            clean_seq,
        }
    }

    // Whether its first pull ended, or it waits for none: a scope the replica does not follow is never pulled.
    pub fn is_first_complete(&self) -> bool {
        self.is_first_complete
    }

    // The checkpoint: the server's epoch, and the seq its rows are the server's through, none while a pull is owed or one of its sums did not match.
    pub fn epoch(&self) -> Option<&str> {
        self.epoch.as_deref()
    }

    pub fn clean_seq(&self) -> Option<u64> {
        self.clean_seq
    }

    pub fn canonical(&self) -> Canonical {
        let epoch = self.epoch.clone().map_or(Json::Null, Json::String);
        let clean_seq = self.clean_seq.map(|seq| Json::Number(Number::count(seq)));
        let checkpoint = ObjectBuilder::new()
            .json("cleanSeq", clean_seq.unwrap_or(Json::Null))
            .json("epoch", epoch)
            .object();
        let pulled = ObjectBuilder::new()
            .json("checkpoint", checkpoint)
            .bool("firstPullComplete", self.is_first_complete);

        Canonical::new(&pulled.object())
    }
}
