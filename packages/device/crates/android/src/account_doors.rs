use std::sync::{Arc, Mutex, PoisonError};

use device_account::account_call::{
    AccountAnswer, AccountCall, CallFault, CallMethod, OpenedSession, ProviderRefusal, Secret,
    hear_report,
};
use device_account::google_door::{self, GoogleEnd, GoogleStep, GoogleWish, SheetAnswer};
use device_account::plan_charge::{PlanCharge, Shop};
use device_account::sign_in_methods::{Provider, SignInMethods, hear_removal};

use crate::events::{ApiFailure, ApiOperation};

// One call to the account's own doors. The phone adds the credential of whoever is signed in.
#[derive(Debug, PartialEq, uniffi::Object)]
pub struct AccountDoorCall(AccountCall);

#[uniffi::export]
impl AccountDoorCall {
    // How the account is opened.
    #[uniffi::constructor]
    pub fn reads_methods() -> AccountDoorCall {
        AccountDoorCall(AccountCall::ReadMethods)
    }

    #[uniffi::constructor]
    pub fn removes(provider: ProviderIo) -> AccountDoorCall {
        AccountDoorCall(AccountCall::RemoveMethod(provider.into()))
    }

    // What the person pays for Windmill One, and where.
    #[uniffi::constructor]
    pub fn reads_subscription() -> AccountDoorCall {
        AccountDoorCall(AccountCall::ReadSubscription)
    }

    pub fn method(&self) -> CallMethodOut {
        match self.0.method() {
            CallMethod::Get => CallMethodOut::Get,
            CallMethod::Post => CallMethodOut::Post,
            CallMethod::Delete => CallMethodOut::Delete,
        }
    }

    pub fn path(&self) -> String {
        self.0.path().to_owned()
    }

    pub fn body(&self) -> Option<String> {
        self.0.body()
    }

    // The name it is told under where it fails.
    pub fn operation(&self) -> ApiOperation {
        match self.0 {
            AccountCall::ReadMethods => ApiOperation::ReadSignInMethods,
            AccountCall::RemoveMethod(Provider::Google) => ApiOperation::RemoveGoogle,
            AccountCall::RemoveMethod(Provider::Apple) => ApiOperation::RemoveApple,
            AccountCall::CloseAccount(_) => ApiOperation::CloseAccount,
            AccountCall::ReadSubscription => ApiOperation::ReadSubscription,
            AccountCall::MintGoogleNonce => ApiOperation::RequestGoogleNonce,
            AccountCall::SendGoogleStatement(_) => ApiOperation::SendGoogleStatement,
            AccountCall::SendAppleReturn { .. } => ApiOperation::SendAppleReturn,
            AccountCall::CreateAppleAccount(_) => ApiOperation::CreateAppleAccount,
            AccountCall::ProveAppleAccount { .. } => ApiOperation::VerifyCode,
            AccountCall::ReportAnswer(_) => ApiOperation::ReportAnswer,
        }
    }
}

impl AccountDoorCall {
    pub(crate) fn new(call: AccountCall) -> AccountDoorCall {
        AccountDoorCall(call)
    }
}

#[derive(uniffi::Enum)]
#[uniffi(name = "CallMethod")]
pub enum CallMethodOut {
    Get,
    Post,
    Delete,
}

#[derive(Clone, Copy, uniffi::Enum)]
#[uniffi(name = "Provider")]
pub enum ProviderIo {
    Google,
    Apple,
}

impl From<ProviderIo> for Provider {
    fn from(provider: ProviderIo) -> Self {
        match provider {
            ProviderIo::Google => Provider::Google,
            ProviderIo::Apple => Provider::Apple,
        }
    }
}

// How the account is opened: by its mail always, and by each provider it has.
#[derive(uniffi::Record)]
#[uniffi(name = "SignInMethods")]
pub struct SignInMethodsOut {
    pub email: String,
    pub google: Option<String>,
    pub apple: Option<AppleMethodOut>,
}

#[derive(uniffi::Record)]
#[uniffi(name = "AppleMethod")]
pub struct AppleMethodOut {
    pub email: String,
    // The person hides the address from us.
    pub is_hidden: bool,
}

impl From<SignInMethods> for SignInMethodsOut {
    fn from(methods: SignInMethods) -> Self {
        SignInMethodsOut {
            email: methods.email().to_owned(),
            google: methods.google().map(str::to_owned),
            apple: methods.apple().map(|apple| AppleMethodOut {
                email: apple.email().to_owned(),
                is_hidden: apple.is_hidden(),
            }),
        }
    }
}

#[derive(uniffi::Record)]
#[uniffi(name = "HeardMethods")]
pub struct HeardMethodsOut {
    pub methods: Option<SignInMethodsOut>,
    pub failure: Option<ApiFailure>,
}

// What the account answered about how it is opened, or neither status nor body where no answer came.
#[uniffi::export]
pub fn hear_sign_in_methods(status: Option<u16>, body: Vec<u8>) -> HeardMethodsOut {
    let answer = status.map(|status| (status, body.as_slice()));

    match SignInMethods::heard(AccountAnswer::new(answer)) {
        Ok(methods) => HeardMethodsOut {
            methods: Some(methods.into()),
            failure: None,
        },
        Err(fault) => HeardMethodsOut {
            methods: None,
            failure: Some(fault.into()),
        },
    }
}

#[derive(uniffi::Record)]
#[uniffi(name = "HeardRemoval")]
pub struct HeardRemovalOut {
    // Why the provider's door still stands, or none where it is gone.
    pub refusal: Option<ProviderRefusalOut>,
    pub failure: Option<ApiFailure>,
}

// What the account answered to a removal, or no status where no answer came.
#[uniffi::export]
pub fn hear_method_removal(status: Option<u16>) -> HeardRemovalOut {
    let answer = AccountAnswer::new(status.map(|status| (status, [].as_slice())));

    match hear_removal(answer) {
        Ok(()) => HeardRemovalOut {
            refusal: None,
            failure: None,
        },
        Err((refusal, fault)) => HeardRemovalOut {
            refusal: Some(refusal.into()),
            failure: Some(fault.into()),
        },
    }
}

#[derive(uniffi::Enum)]
#[uniffi(name = "Shop")]
pub enum ShopOut {
    GooglePlay,
    AppStore,
    Web,
}

impl From<Shop> for ShopOut {
    fn from(shop: Shop) -> Self {
        match shop {
            Shop::GooglePlay => ShopOut::GooglePlay,
            Shop::AppStore => ShopOut::AppStore,
            Shop::Web => ShopOut::Web,
        }
    }
}

// What becomes of a person's payments once their account is deleted, which cancels nothing at a shop.
#[derive(uniffi::Enum)]
#[uniffi(name = "PlanCharge")]
pub enum PlanChargeOut {
    Nothing,
    // Each of these shops charges until the person cancels there.
    GoesOn { shops: Vec<ShopOut> },
    // The person has cancelled already, and the shop charges no more.
    RunsOut { shop: ShopOut },
}

impl From<PlanCharge> for PlanChargeOut {
    fn from(charge: PlanCharge) -> Self {
        match charge {
            PlanCharge::Nothing => PlanChargeOut::Nothing,
            PlanCharge::GoesOn(shops) => PlanChargeOut::GoesOn {
                shops: shops.into_iter().map(ShopOut::from).collect(),
            },
            PlanCharge::RunsOut(shop) => PlanChargeOut::RunsOut { shop: shop.into() },
        }
    }
}

#[derive(uniffi::Record)]
#[uniffi(name = "HeardSubscription")]
pub struct HeardSubscriptionOut {
    pub charge: Option<PlanChargeOut>,
    pub failure: Option<ApiFailure>,
}

// What the account answered about its plan, or neither status nor body where no answer came.
#[uniffi::export]
pub fn hear_subscription(status: Option<u16>, body: Vec<u8>) -> HeardSubscriptionOut {
    let answer = status.map(|status| (status, body.as_slice()));

    match PlanCharge::heard(AccountAnswer::new(answer)) {
        Ok(charge) => HeardSubscriptionOut {
            charge: Some(charge.into()),
            failure: None,
        },
        Err(fault) => HeardSubscriptionOut {
            charge: None,
            failure: Some(fault.into()),
        },
    }
}

// Why a report of an answer was not taken, by its answer's status or by no status where none came. None where it was.
#[uniffi::export]
pub fn hear_answer_report(status: Option<u16>) -> Option<ApiFailure> {
    let answer = AccountAnswer::new(status.map(|status| (status, [].as_slice())));

    hear_report(answer).err().map(ApiFailure::from)
}

#[derive(uniffi::Enum)]
#[uniffi(name = "ProviderRefusal")]
pub enum ProviderRefusalOut {
    // The provider said nothing that the account could use.
    ProviderFailed,
    // The phone has no way to the provider. Nothing went wrong.
    NotOnPhone,
    // What the provider knows a person by opens another account.
    OpensAnother,
    SignedOut,
    NewerAppAlone,
    NotNow,
    NoAnswer,
}

impl From<ProviderRefusal> for ProviderRefusalOut {
    fn from(refusal: ProviderRefusal) -> Self {
        match refusal {
            ProviderRefusal::ProviderFailed => ProviderRefusalOut::ProviderFailed,
            ProviderRefusal::NotOnPhone => ProviderRefusalOut::NotOnPhone,
            ProviderRefusal::OpensAnother => ProviderRefusalOut::OpensAnother,
            ProviderRefusal::SignedOut => ProviderRefusalOut::SignedOut,
            ProviderRefusal::NewerAppAlone => ProviderRefusalOut::NewerAppAlone,
            ProviderRefusal::NotNow => ProviderRefusalOut::NotNow,
            ProviderRefusal::NoAnswer => ProviderRefusalOut::NoAnswer,
        }
    }
}

// The way through Google's door. It says what to do now, and hears what came of that.
#[derive(uniffi::Object)]
pub struct GoogleDoor(Mutex<google_door::GoogleDoor>);

#[uniffi::export]
impl GoogleDoor {
    #[uniffi::constructor]
    pub fn new(wish: GoogleWishIn) -> GoogleDoor {
        GoogleDoor(Mutex::new(google_door::GoogleDoor::new(wish.into())))
    }

    pub fn next(&self) -> GoogleNextOut {
        let door = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let call = match door.step() {
            GoogleStep::AsksNonce => AccountCall::MintGoogleNonce,
            GoogleStep::SendsStatement(statement) => {
                AccountCall::SendGoogleStatement(statement.clone())
            }
            GoogleStep::ShowsSheet { nonce } => {
                return GoogleNextOut::ShowsSheet {
                    nonce: nonce.clone(),
                };
            }
            GoogleStep::Over(end) => {
                return GoogleNextOut::Over {
                    end: end.clone().into(),
                };
            }
        };

        GoogleNextOut::Calls {
            call: Arc::new(AccountDoorCall(call)),
        }
    }

    // What the service answered to the call, or neither where no answer came. It says what of that there is to report.
    pub fn hear_call(&self, status: Option<u16>, body: Vec<u8>) -> Option<ApiFailure> {
        let answer = status.map(|status| (status, body.as_slice()));
        let mut door = self.0.lock().unwrap_or_else(PoisonError::into_inner);

        door.hear_call(AccountAnswer::new(answer)).map(ApiFailure::from)
    }

    // What Google signed of who the person is.
    pub fn hear_statement(&self, statement: &str) {
        self.hear_sheet(SheetAnswer::Statement(Secret::new(statement)));
    }

    pub fn hear_no_statement(&self, why: NoStatementIn) {
        self.hear_sheet(match why {
            NoStatementIn::Closed => SheetAnswer::Closed,
            NoStatementIn::NotOnPhone => SheetAnswer::NotOnPhone,
            NoStatementIn::Failed => SheetAnswer::Failed,
        });
    }
}

impl GoogleDoor {
    fn hear_sheet(&self, answer: SheetAnswer) {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).hear_sheet(answer);
    }
}

#[derive(uniffi::Enum)]
#[uniffi(name = "GoogleWish")]
pub enum GoogleWishIn {
    SignIn,
    // A second door to the account that is signed in.
    Add,
}

impl From<GoogleWishIn> for GoogleWish {
    fn from(wish: GoogleWishIn) -> Self {
        match wish {
            GoogleWishIn::SignIn => GoogleWish::SignIn,
            GoogleWishIn::Add => GoogleWish::Add,
        }
    }
}

// Why Google's sheet gave no statement.
#[derive(uniffi::Enum)]
#[uniffi(name = "NoStatement")]
pub enum NoStatementIn {
    // The person closed it.
    Closed,
    // The phone has no Google account or no Google services.
    NotOnPhone,
    Failed,
}

#[derive(uniffi::Enum)]
#[uniffi(name = "GoogleNext")]
pub enum GoogleNextOut {
    Calls { call: Arc<AccountDoorCall> },
    // The nonce goes to Google exactly as it is.
    ShowsSheet { nonce: String },
    Over { end: GoogleEndOut },
}

#[derive(uniffi::Enum)]
#[uniffi(name = "GoogleEnd")]
pub enum GoogleEndOut {
    SignedIn { session: Arc<DoorSession> },
    Added,
    Closed,
    Refused { why: ProviderRefusalOut },
}

impl From<GoogleEnd> for GoogleEndOut {
    fn from(end: GoogleEnd) -> Self {
        match end {
            GoogleEnd::SignedIn(session) => GoogleEndOut::SignedIn {
                session: Arc::new(DoorSession::new(session)),
            },
            GoogleEnd::Added => GoogleEndOut::Added,
            GoogleEnd::Closed => GoogleEndOut::Closed,
            GoogleEnd::Refused(why) => GoogleEndOut::Refused { why: why.into() },
        }
    }
}

// The session that a provider opened. It is no record, so nothing prints its credential.
#[derive(uniffi::Object)]
pub struct DoorSession(OpenedSession);

#[uniffi::export]
impl DoorSession {
    pub fn account(&self) -> String {
        self.0.person.account().as_str().to_owned()
    }

    pub fn credential(&self) -> String {
        self.0.credential.as_str().to_owned()
    }

    pub fn name(&self) -> String {
        self.0.person.name().to_owned()
    }

    pub fn email(&self) -> String {
        self.0.person.email().to_owned()
    }
}

impl DoorSession {
    pub(crate) fn new(session: OpenedSession) -> DoorSession {
        DoorSession(session)
    }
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
