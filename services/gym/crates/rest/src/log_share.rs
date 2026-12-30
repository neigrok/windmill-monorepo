use product_gym::addresses::AppOrigin;
use product_gym::share::{LogShare, ShareScope};
use product_gym::time::Period;
use serde::Serialize;

// What a link opens of a log and for how long, as anyone who has the link may know it.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShareTermsOut {
    mode: &'static str,
    scope: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    from: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    until: Option<u64>,
    created_at: u64,
    expires_at: u64,
}

impl From<&LogShare> for ShareTermsOut {
    fn from(share: &LogShare) -> Self {
        let period = match share.scope() {
            ShareScope::All => None,
            ShareScope::Range(period) => Some(period),
        };

        Self {
            mode: share.mode().name(),
            scope: share.scope().name(),
            from: period.map(Period::from).map(|from| from.millis()),
            until: period.map(Period::until).map(|until| until.millis()),
            created_at: share.created_at().millis(),
            expires_at: share.expires_at().millis(),
        }
    }
}

// A link to a log, as its owner keeps it and hands it on.
#[derive(Serialize)]
pub struct LogShareOut {
    id: String,
    token: String,
    url: String,
    #[serde(flatten)]
    terms: ShareTermsOut,
}

impl LogShareOut {
    pub fn new(share: &LogShare, origin: &AppOrigin) -> Self {
        Self {
            id: share.id().as_str().to_owned(),
            token: share.token().as_str().to_owned(),
            url: origin.log_share_url(share.token()),
            terms: ShareTermsOut::from(share),
        }
    }
}

#[derive(Serialize)]
pub struct LogSharesOut {
    shares: Vec<LogShareOut>,
}

impl LogSharesOut {
    pub fn new(shares: &[LogShare], origin: &AppOrigin) -> Self {
        Self {
            shares: shares.iter().map(|share| LogShareOut::new(share, origin)).collect(),
        }
    }
}
