use crate::account::{Account, AccountId};
use crate::agent_client::{AgentClient, ClientId};
use crate::agent_key::AgentKey;
use crate::ai_answer::{AiFeature, StandingAnswer};
use crate::apple_revoke::AppleRevoke;
use crate::apple_ticket::AppleTicket;
use crate::apple_walk::AppleWalk;
use crate::challenge::Challenge;
use crate::connection::{Connection, TokenPair};
use crate::consent::Consent;
use crate::door::Door;
use crate::feedback::Feedback;
use crate::installation::{Installation, NetworkCount};
use crate::ledger::LedgerCursor;
use crate::membership::Entitlement;
use crate::owed::Owing;
use crate::owed_call::OwedCall;
use crate::owed_unbind::OwedUnbind;
use crate::period_grant::PeriodGrant;
use crate::restore_key::RestoreKey;
use crate::server_event::ServerEvent;
use crate::session::Session;
use crate::sign_in::SignInMail;
use crate::telemetry::{EventBatch, UntoldEvent};

// Everything one action writes, in one transaction. Each entity is saved over the version it was loaded at.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Batch {
    accounts: Vec<Account>,
    erased_accounts: Vec<Account>,
    mails: Vec<SignInMail>,
    doors: Vec<Door>,
    removed_doors: Vec<Door>,
    tickets: Vec<AppleTicket>,
    walks: Vec<AppleWalk>,
    removed_walks: Vec<AppleWalk>,
    challenges: Vec<Challenge>,
    spent_challenges: Vec<Challenge>,
    sessions: Vec<Session>,
    ended_sessions: Vec<Session>,
    restore_keys: Vec<RestoreKey>,
    keys: Vec<AgentKey>,
    ended_keys: Vec<AgentKey>,
    clients: Vec<AgentClient>,
    consents: Vec<Consent>,
    spent_consents: Vec<Consent>,
    connections: Vec<Connection>,
    ended_connections: Vec<Connection>,
    forgotten_tokens: Vec<(AccountId, ClientId)>,
    token_pairs: Vec<TokenPair>,
    owings: Vec<Owing>,
    apple_revokes: Vec<AppleRevoke>,
    removed_apple_revokes: Vec<AppleRevoke>,
    calls: Vec<OwedCall>,
    removed_calls: Vec<OwedCall>,
    dropped_credentials: Vec<String>,
    held_accounts: Vec<AccountId>,
    ledger_cursor: Option<LedgerCursor>,
    replaces_entitlements: bool,
    entitlements: Vec<Entitlement>,
    grants: Vec<PeriodGrant>,
    removed_grants: Vec<PeriodGrant>,
    unbinds: Vec<OwedUnbind>,
    removed_unbinds: Vec<OwedUnbind>,
    events: Vec<ServerEvent>,
    answers: Vec<StandingAnswer>,
    installations: Vec<Installation>,
    network_counts: Vec<NetworkCount>,
    app_events: Vec<EventBatch>,
    told_events: Vec<UntoldEvent>,
    feedback: Vec<Feedback>,
}

impl Batch {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn save_account(&mut self, account: Account) {
        self.accounts.push(account);
    }

    // The account under a name the product services have yet to hear.
    pub fn save_named_account(&mut self, account: Account) {
        self.owings.push(Owing::AccountNamed {
            account: account.id(),
            name: account.name().clone(),
        });
        self.accounts.push(account);
    }

    pub fn erase_account(&mut self, account: Account) {
        self.erased_accounts.push(account);
    }

    pub fn save_mail(&mut self, mail: SignInMail) {
        self.mails.push(mail);
    }

    pub fn save_door(&mut self, door: Door) {
        self.doors.push(door);
    }

    pub fn remove_door(&mut self, door: Door) {
        self.removed_doors.push(door);
    }

    pub fn save_ticket(&mut self, ticket: AppleTicket) {
        self.tickets.push(ticket);
    }

    pub fn save_walk(&mut self, walk: AppleWalk) {
        self.walks.push(walk);
    }

    pub fn remove_walk(&mut self, walk: AppleWalk) {
        self.removed_walks.push(walk);
    }

    pub fn save_challenge(&mut self, challenge: Challenge) {
        self.challenges.push(challenge);
    }

    pub fn spend_challenge(&mut self, challenge: Challenge) {
        self.spent_challenges.push(challenge);
    }

    pub fn save_session(&mut self, session: Session) {
        self.sessions.push(session);
    }

    pub fn end_session(&mut self, session: Session) {
        self.owings.push(Owing::SessionEnded {
            session: session.id(),
        });
        self.ended_sessions.push(session);
    }

    pub fn save_restore_key(&mut self, key: RestoreKey) {
        self.restore_keys.push(key);
    }

    pub fn save_key(&mut self, key: AgentKey) {
        self.keys.push(key);
    }

    pub fn end_key(&mut self, key: AgentKey) {
        self.owings.push(Owing::KeyEnded { key: key.id() });
        self.ended_keys.push(key);
    }

    pub fn save_client(&mut self, client: AgentClient) {
        self.clients.push(client);
    }

    pub fn save_consent(&mut self, consent: Consent) {
        self.consents.push(consent);
    }

    pub fn spend_consent(&mut self, consent: Consent) {
        self.spent_consents.push(consent);
    }

    pub fn save_connection(&mut self, connection: Connection) {
        self.connections.push(connection);
    }

    // No token from before it serves under it.
    pub fn begin_connection(&mut self, connection: Connection) {
        self.forgotten_tokens.push((connection.account(), connection.client().clone()));
        self.connections.push(connection);
    }

    pub fn end_connection(&mut self, connection: Connection) {
        self.owings.push(Owing::ConnectionEnded {
            connection: connection.id(),
        });
        self.forgotten_tokens.push((connection.account(), connection.client().clone()));
        self.ended_connections.push(connection);
    }

    pub fn save_tokens(&mut self, pair: TokenPair) {
        self.token_pairs.push(pair);
    }

    pub fn owe(&mut self, owing: Owing) {
        self.owings.push(owing);
    }

    pub fn erased_accounts(&self) -> &[Account] {
        &self.erased_accounts
    }

    pub fn accounts(&self) -> &[Account] {
        &self.accounts
    }

    pub fn mails(&self) -> &[SignInMail] {
        &self.mails
    }

    pub fn doors(&self) -> &[Door] {
        &self.doors
    }

    pub fn removed_doors(&self) -> &[Door] {
        &self.removed_doors
    }

    pub fn tickets(&self) -> &[AppleTicket] {
        &self.tickets
    }

    pub fn walks(&self) -> &[AppleWalk] {
        &self.walks
    }

    pub fn removed_walks(&self) -> &[AppleWalk] {
        &self.removed_walks
    }

    pub fn challenges(&self) -> &[Challenge] {
        &self.challenges
    }

    pub fn spent_challenges(&self) -> &[Challenge] {
        &self.spent_challenges
    }

    pub fn sessions(&self) -> &[Session] {
        &self.sessions
    }

    pub fn ended_sessions(&self) -> &[Session] {
        &self.ended_sessions
    }

    pub fn restore_keys(&self) -> &[RestoreKey] {
        &self.restore_keys
    }

    pub fn keys(&self) -> &[AgentKey] {
        &self.keys
    }

    pub fn ended_keys(&self) -> &[AgentKey] {
        &self.ended_keys
    }

    pub fn clients(&self) -> &[AgentClient] {
        &self.clients
    }

    pub fn consents(&self) -> &[Consent] {
        &self.consents
    }

    pub fn spent_consents(&self) -> &[Consent] {
        &self.spent_consents
    }

    pub fn connections(&self) -> &[Connection] {
        &self.connections
    }

    pub fn ended_connections(&self) -> &[Connection] {
        &self.ended_connections
    }

    pub fn forgotten_tokens(&self) -> &[(AccountId, ClientId)] {
        &self.forgotten_tokens
    }

    pub fn token_pairs(&self) -> &[TokenPair] {
        &self.token_pairs
    }

    pub fn owings(&self) -> &[Owing] {
        &self.owings
    }

    pub fn save_apple_revoke(&mut self, revoke: AppleRevoke) {
        self.apple_revokes.push(revoke);
    }

    pub fn remove_apple_revoke(&mut self, revoke: AppleRevoke) {
        self.removed_apple_revokes.push(revoke);
    }

    pub fn save_call(&mut self, call: OwedCall) {
        self.calls.push(call);
    }

    pub fn remove_call(&mut self, call: OwedCall) {
        self.removed_calls.push(call);
    }

    // The row of an ended session, key or connection, by the id the services knew it by.
    pub fn drop_credential(&mut self, id: String) {
        self.dropped_credentials.push(id);
    }

    pub fn apple_revokes(&self) -> &[AppleRevoke] {
        &self.apple_revokes
    }

    pub fn removed_apple_revokes(&self) -> &[AppleRevoke] {
        &self.removed_apple_revokes
    }

    pub fn calls(&self) -> &[OwedCall] {
        &self.calls
    }

    pub fn removed_calls(&self) -> &[OwedCall] {
        &self.removed_calls
    }

    pub fn dropped_credentials(&self) -> &[String] {
        &self.dropped_credentials
    }
    // Accounts that what is written here belongs to, kept from an erasure until it is written.
    pub fn hold_accounts(&mut self, accounts: Vec<AccountId>) {
        self.held_accounts = accounts;
    }

    pub fn move_ledger_cursor(&mut self, cursor: LedgerCursor) {
        self.ledger_cursor = Some(cursor);
    }

    // The entitlements saved here are all there are.
    pub fn replace_entitlements(&mut self) {
        self.replaces_entitlements = true;
    }

    pub fn save_entitlement(&mut self, entitlement: Entitlement) {
        self.entitlements.push(entitlement);
    }

    pub fn save_grant(&mut self, grant: PeriodGrant) {
        self.grants.push(grant);
    }

    pub fn remove_grant(&mut self, grant: PeriodGrant) {
        self.removed_grants.push(grant);
    }

    pub fn save_unbind(&mut self, unbind: OwedUnbind) {
        self.unbinds.push(unbind);
    }

    pub fn remove_unbind(&mut self, unbind: OwedUnbind) {
        self.removed_unbinds.push(unbind);
    }

    pub fn record_app_events(&mut self, events: EventBatch) {
        self.app_events.push(events);
    }

    pub fn save_told_event(&mut self, event: UntoldEvent) {
        self.told_events.push(event);
    }

    pub fn record_feedback(&mut self, feedback: Feedback) {
        self.feedback.push(feedback);
    }

    pub fn save_answer(&mut self, answer: StandingAnswer) {
        if answer.feature() == AiFeature::Echoes {
            self.owings.push(Owing::EchoesAnswered {
                account: answer.account(),
                answer: answer.answer(),
                answered_at: answer.answered_at(),
            });
        }
        self.answers.push(answer);
    }

    pub fn save_installation(&mut self, installation: Installation) {
        self.installations.push(installation);
    }

    pub fn save_network_count(&mut self, count: NetworkCount) {
        self.network_counts.push(count);
    }

    pub fn record_event(&mut self, event: ServerEvent) {
        self.events.push(event);
    }

    pub fn held_accounts(&self) -> &[AccountId] {
        &self.held_accounts
    }

    pub fn ledger_cursor(&self) -> Option<&LedgerCursor> {
        self.ledger_cursor.as_ref()
    }

    pub fn replaces_entitlements(&self) -> bool {
        self.replaces_entitlements
    }

    pub fn entitlements(&self) -> &[Entitlement] {
        &self.entitlements
    }

    pub fn grants(&self) -> &[PeriodGrant] {
        &self.grants
    }

    pub fn removed_grants(&self) -> &[PeriodGrant] {
        &self.removed_grants
    }

    pub fn unbinds(&self) -> &[OwedUnbind] {
        &self.unbinds
    }

    pub fn removed_unbinds(&self) -> &[OwedUnbind] {
        &self.removed_unbinds
    }

    pub fn events(&self) -> &[ServerEvent] {
        &self.events
    }

    pub fn answers(&self) -> &[StandingAnswer] {
        &self.answers
    }

    pub fn installations(&self) -> &[Installation] {
        &self.installations
    }

    pub fn network_counts(&self) -> &[NetworkCount] {
        &self.network_counts
    }

    pub fn app_events(&self) -> &[EventBatch] {
        &self.app_events
    }

    pub fn told_events(&self) -> &[UntoldEvent] {
        &self.told_events
    }

    pub fn feedback(&self) -> &[Feedback] {
        &self.feedback
    }
}
