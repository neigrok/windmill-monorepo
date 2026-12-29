use crate::account::Account;
use crate::apple_ticket::AppleTicket;
use crate::door::Door;
use crate::owed::Owing;
use crate::session::Session;
use crate::sign_in::SignInMail;

// Everything one action writes, in one transaction. Each entity is saved over the version it was loaded at.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Batch {
    accounts: Vec<Account>,
    mails: Vec<SignInMail>,
    doors: Vec<Door>,
    removed_doors: Vec<Door>,
    tickets: Vec<AppleTicket>,
    sessions: Vec<Session>,
    ended_sessions: Vec<Session>,
    owings: Vec<Owing>,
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

    pub fn save_session(&mut self, session: Session) {
        self.sessions.push(session);
    }

    pub fn end_session(&mut self, session: Session) {
        self.owings.push(Owing::SessionEnded {
            session: session.id(),
        });
        self.ended_sessions.push(session);
    }

    pub fn owe(&mut self, owing: Owing) {
        self.owings.push(owing);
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

    pub fn sessions(&self) -> &[Session] {
        &self.sessions
    }

    pub fn ended_sessions(&self) -> &[Session] {
        &self.ended_sessions
    }

    pub fn owings(&self) -> &[Owing] {
        &self.owings
    }
}
