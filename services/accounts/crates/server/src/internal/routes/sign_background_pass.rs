use actions::action::Action;
use actions::check_background_use::{BackgroundUse, CheckBackgroundUse, Permission};
use axum::Json;
use axum::body::Bytes;
use axum::extract::State;
use domain::account::AccountId;
use domain::ai_answer::AiFeature;
use domain::ai_pass::{PassClaims, PassClient, PassPlan, PassSubject};
use domain::owed::ProductService;
use uuid::Uuid;

use crate::internal::askers::Asker;
use crate::internal::errors::InternalError;
use crate::internal::routes::InternalApp;
use crate::internal::schemas::{BackgroundPassIn, BackgroundPassOut};

// Journal writes Echoes while the person is away. Its pass holds no plan: that work has a pool of its own.
pub async fn sign_background_pass(
    State(app): State<InternalApp>,
    Asker(asker): Asker,
    body: Bytes,
) -> Result<Json<BackgroundPassOut>, InternalError> {
    if asker != ProductService::Journal {
        return Err(InternalError::AnothersDoor(asker));
    }
    let sent: BackgroundPassIn = serde_json::from_slice(&body)
        .map_err(|_| InternalError::Malformed("an account and a feature, echoes"))?;
    let feature = AiFeature::parse(&sent.feature)
        .filter(|feature| *feature == AiFeature::Echoes)
        .ok_or(InternalError::Malformed("an account and a feature, echoes"))?;
    let passes = app.ai.passes().ok_or(InternalError::NoPasses)?;
    let account = Uuid::try_parse(&sent.account).map_err(|_| InternalError::NoAccount)?;

    let account = AccountId::new(account);
    let asked = BackgroundUse { account, feature };
    match CheckBackgroundUse::new(app.workbench.clone()).run(&asked).await? {
        Permission::Given => {}
        Permission::Unasked => return Err(InternalError::FeatureUnasked),
        Permission::Off => return Err(InternalError::FeatureOff),
        Permission::NoAccount => return Err(InternalError::NoAccount),
    }

    let subject = PassSubject::Account {
        account,
        plan: PassPlan::None,
        installation: None,
    };
    let claims = PassClaims::new(subject, PassClient::Server, app.workbench.clock.now());
    Ok(Json(BackgroundPassOut {
        pass: passes.signer.sign(&claims),
        expires_at: claims.expires_at().get(),
    }))
}
