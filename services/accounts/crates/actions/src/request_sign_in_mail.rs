use std::sync::Arc;

use domain::account::Email;
use domain::batch::Batch;
use domain::mail::{Letter, Postman, Undelivered};
use domain::owed_call::ProductDoors;
use domain::sign_in::{ForkSource, Reviewer};

use crate::action::{Action, ActionError, AttemptError, Workbench};

// Where the mail is asked from: an app types the code, a browser follows the link.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AskedFrom {
    App,
    Web,
}

pub struct SignInMailRequest {
    pub email: Email,
    pub asked_from: AskedFrom,
    pub fork_source: Option<ForkSource>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum MailOutcome {
    Sent,
    TooManyMails,
    Undelivered(Undelivered),
}

pub struct RequestSignInMail<P, D> {
    workbench: Workbench,
    postman: Arc<P>,
    doors: Arc<D>,
    reviewer: Option<Reviewer>,
}

impl<P: Postman, D: ProductDoors> RequestSignInMail<P, D> {
    pub fn new(
        workbench: Workbench,
        postman: Arc<P>,
        doors: Arc<D>,
        reviewer: Option<Reviewer>,
    ) -> Self {
        Self {
            workbench,
            postman,
            doors,
            reviewer,
        }
    }

    // The mail is kept before it is sent, so whatever arrives signs in.
    pub async fn send(&self, request: &SignInMailRequest) -> Result<MailOutcome, ActionError> {
        let letter = match self.run(request).await? {
            Kept::ToSend(letter) => letter,
            Kept::ForReviewer => return Ok(MailOutcome::Sent),
            Kept::TooMany => return Ok(MailOutcome::TooManyMails),
        };

        // A roadmap that is described late or never is mailed as a plain link.
        let letter = match (letter, &request.fork_source) {
            (Letter::Link(link), Some(source)) => match self.doors.describe(source).await {
                Some(description) => Letter::ForkLink(link, description),
                None => Letter::Link(link),
            },
            (letter, _) => letter,
        };
        match self.postman.deliver(&request.email, &letter).await {
            Ok(()) => Ok(MailOutcome::Sent),
            Err(undelivered) => Ok(MailOutcome::Undelivered(undelivered)),
        }
    }
}

pub enum Kept {
    ToSend(Letter),
    // Their code is the one they were given, so nothing is sent.
    ForReviewer,
    TooMany,
}

impl<P: Postman, D: ProductDoors> Action for RequestSignInMail<P, D> {
    type Input = SignInMailRequest;
    type Outcome = Kept;

    async fn attempt(&self, request: &SignInMailRequest) -> Result<Kept, AttemptError> {
        let Workbench {
            database,
            clock,
            mint,
        } = &self.workbench;
        let mailbox = database.sign_in_mails().find_mailbox(&request.email).await?;

        let now = clock.now();
        let link = mint.token();
        let reviewers_code =
            self.reviewer.as_ref().and_then(|reviewer| reviewer.code_at(&request.email));
        let code = reviewers_code.cloned().unwrap_or_else(|| mint.code());
        let next = mailbox.next_mail(link.digest(), &code, request.fork_source.clone(), now);
        let Ok(mail) = next else {
            return Ok(Kept::TooMany);
        };

        let mut batch = Batch::new();
        batch.save_mail(mail);
        database.commit(&batch, now).await?;

        if reviewers_code.is_some() {
            return Ok(Kept::ForReviewer);
        }
        match request.asked_from {
            AskedFrom::App => Ok(Kept::ToSend(Letter::Code(code))),
            AskedFrom::Web => Ok(Kept::ToSend(Letter::Link(link))),
        }
    }
}
