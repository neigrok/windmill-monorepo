use product_gym::addresses::AppOrigin;
use product_gym::share::WorkoutShare;
use serde::Serialize;

// The link a workout is read by, as its owner hands it on.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkoutShareOut {
    token: String,
    url: String,
    expires_at: u64,
}

impl WorkoutShareOut {
    pub fn new(share: &WorkoutShare, origin: &AppOrigin) -> Self {
        Self {
            token: share.token().as_str().to_owned(),
            url: origin.share_url(share.token()),
            expires_at: share.expires_at().millis(),
        }
    }
}
