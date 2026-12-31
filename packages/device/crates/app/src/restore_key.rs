use std::sync::PoisonError;

use device_account::account_desk::AccountDesk;
use device_account::phone_stores::PhoneStores;
use device_account::restore_key::{KeyMaking, KeyTask, RestoreDoor, Restored};
use device_kit::errors::StoreError;
use device_kit::service_call::{CallFault, ServiceAnswer};
use sync_core::id::AccountId;
use sync_replica_sqlite::entropy::SystemEntropy;

use crate::device::Device;
use crate::report::CallName;
use crate::turn::Turn;

// The key by which a person's next phone opens signed in. The credentials are the accounts whose own the phone keeps.
impl Device {
    // Asked wherever the account came to rest. None where nothing is to be done, or a store does not say.
    pub fn key_task(&self, credentials: &[AccountId]) -> (Option<KeyTask>, Turn) {
        let call = CallName::new("restore_key.task");
        let (task, turn) = self.ask_desk(call, |desk, stores| {
            desk.key_task(stores, credentials, &SystemEntropy)
        });

        (task.flatten(), turn)
    }

    // What the accounts service answered to the public half, with what there is to report of it.
    pub fn hear_key_kept(
        &self,
        making: &KeyMaking,
        answer: ServiceAnswer<'_>,
    ) -> (Turn, Option<CallFault>) {
        let call = CallName::new("restore_key.hear_kept");
        let (fault, turn) = self.ask_desk(call, |_, stores| making.hear(stores.phone(), answer));

        (turn, fault.flatten())
    }

    pub fn key_let_go(&self, credentials: &[AccountId]) -> Turn {
        let call = CallName::new("restore_key.let_go");

        self.ask_desk(call, |desk, stores| desk.key_let_go(stores, credentials)).1
    }

    // Where a store does not say whether the session is awaited nobody signs in by it.
    pub fn end_restore(&self, door: &RestoreDoor, credentials: &[AccountId]) -> (Restored, Turn) {
        let call = CallName::new("restore_key.end_restore");
        let (restored, turn) = self.ask_desk(call, |desk, stores| {
            desk.end_restore(stores, credentials, door)
        });

        (restored.unwrap_or_else(|| door.unwanted()), turn)
    }

    // No change of account goes on meanwhile.
    fn ask_desk<T>(
        &self,
        call: CallName,
        ask: impl FnOnce(&AccountDesk, &PhoneStores<'_>) -> Result<T, StoreError>,
    ) -> (Option<T>, Turn) {
        self.read_stores(call, |stores| {
            let desk = self.account.lock().unwrap_or_else(PoisonError::into_inner);
            ask(&desk, stores)
        })
    }
}
