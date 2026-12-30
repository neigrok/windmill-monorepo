use std::mem;

use device_ai::ids::CallId;
use device_ai::passes::{PassNumber, PassSeat, PassUse};
use device_ai::wire::live::LiveReader;
use sync_core::id::AccountId;

use crate::talk::orders::{RequestNumber, TalkOrder, TalkRequest};

// What Talk has to be done, in its order, until whoever carries it takes it along. Every request goes by a number of its own.
#[derive(Debug, Default)]
pub struct Errands {
    last_number: RequestNumber,
    orders: Vec<TalkOrder>,
}

impl Errands {
    const LABEL: &'static str = "talk";

    // Everything that was asked for is let go of, and no answer to it is heard for one to these.
    pub fn after(other: &Errands) -> Errands {
        Errands {
            last_number: other.last_number,
            orders: vec![TalkOrder::LetGoOfAll],
        }
    }

    pub fn order(&mut self, order: TalkOrder) {
        self.orders.push(order);
    }

    pub fn let_go(&mut self, number: RequestNumber) {
        self.orders.push(TalkOrder::LetGo(number));
    }

    pub fn read_plan(&mut self, account: &AccountId) -> RequestNumber {
        let number = self.next_number();

        self.orders.push(TalkOrder::ReadPlan {
            number,
            account: account.clone(),
        });
        number
    }

    // `expired` is the pass that the service would not take any more.
    pub fn read(
        &mut self,
        account: &AccountId,
        path: &str,
        expired: Option<PassNumber>,
    ) -> RequestNumber {
        let request = self.request(account, path.to_owned(), expired);
        let number = request.number();

        self.orders.push(TalkOrder::Read(request));
        number
    }

    pub fn open_door(
        &mut self,
        account: &AccountId,
        call: &CallId,
        expired: Option<PassNumber>,
    ) -> RequestNumber {
        let request = self.request(account, LiveReader::path(call, Errands::LABEL), expired);
        let number = request.number();

        self.orders.push(TalkOrder::OpenDoor(request));
        number
    }

    pub fn take(&mut self) -> Vec<TalkOrder> {
        mem::take(&mut self.orders)
    }

    fn request(
        &mut self,
        account: &AccountId,
        path: String,
        expired: Option<PassNumber>,
    ) -> TalkRequest {
        let usage = PassUse::new(PassSeat::Account(account.clone()), "journal.talk", 1);

        TalkRequest::new(self.next_number(), usage, path, expired)
    }

    fn next_number(&mut self) -> RequestNumber {
        self.last_number = self.last_number.next();
        self.last_number
    }
}
