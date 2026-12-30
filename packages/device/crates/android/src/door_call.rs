use device_kit::service_call::{CallFault, CallMethod, ServiceCall};

use crate::events::{ApiFailure, ApiOperation};

// One call to a door of a service. The phone adds the credential of whoever is signed in. It is no record, so nothing prints what it says.
#[derive(Debug, PartialEq, uniffi::Object)]
pub struct DoorCall {
    call: ServiceCall,
    operation: ApiOperation,
}

#[uniffi::export]
impl DoorCall {
    pub fn method(&self) -> CallMethodOut {
        match self.call.method() {
            CallMethod::Get => CallMethodOut::Get,
            CallMethod::Post => CallMethodOut::Post,
            CallMethod::Put => CallMethodOut::Put,
            CallMethod::Delete => CallMethodOut::Delete,
        }
    }

    pub fn path(&self) -> String {
        self.call.path().to_owned()
    }

    pub fn body(&self) -> Option<String> {
        self.call.body().map(str::to_owned)
    }

    // The name it is told under where it fails.
    pub fn operation(&self) -> ApiOperation {
        self.operation
    }
}

impl DoorCall {
    pub(crate) fn new(call: ServiceCall, operation: ApiOperation) -> DoorCall {
        DoorCall { call, operation }
    }
}

#[derive(uniffi::Enum)]
#[uniffi(name = "CallMethod")]
pub enum CallMethodOut {
    Get,
    Post,
    Put,
    Delete,
}

impl From<CallFault> for ApiFailure {
    fn from(fault: CallFault) -> Self {
        match fault {
            CallFault::NoAnswer => ApiFailure::Transport,
            CallFault::Refused => ApiFailure::Http,
            CallFault::Unreadable => ApiFailure::Decode,
        }
    }
}
