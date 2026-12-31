// `POST /internal/v1/subscriptions/{subscriptionId}/refresh`, the id the service's own, in its canonical spelling: the
// subscription's state pulled now from the store that sells it, and applied (spec §5.2).

use std::time::Instant;

use axum::extract::rejection::PathRejection;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::Response;
use domain::Store;
use uuid::Uuid;

use super::StoreDoors;
use super::write::{Recorded, Unanswered, Write};
use crate::internal::{canonical_id, detached};

pub(super) async fn refresh(
    State(doors): State<StoreDoors>,
    subscription_id: Result<Path<String>, PathRejection>,
) -> Response {
    let subscription_id = subscription_id
        .ok()
        .and_then(|Path(subscription_id)| canonical_id(&subscription_id));
    detached(async move {
        let started = Instant::now();
        let refresh = doors.refreshed(subscription_id).await;
        refresh.log(started.elapsed(), &doors.app_store.recurring_failures);
        refresh.answer()
    })
    .await
}

impl StoreDoors {
    // The pulled state is applied as any observation is; it binds nothing a hint does not.
    async fn refreshed(&self, subscription_id: Option<Uuid>) -> Write {
        let unknown = |unanswered| Write::refresh(None, None, Err(unanswered));
        let Some(subscription_id) = subscription_id else {
            return unknown(Unanswered::refused_as_asked("invalid_subscription_id"));
        };
        let subscription = match self.app_store.ledger.subscription(subscription_id).await {
            Ok(Some(subscription)) => subscription,
            Ok(None) => {
                return unknown(Unanswered::Refused {
                    status: StatusCode::NOT_FOUND,
                    answer: "unknown_subscription",
                    code: "unknown_subscription",
                    warned: false,
                });
            }
            Err(failure) => {
                return unknown(Unanswered::LedgerFailed {
                    outcome: "read_failed",
                    failure,
                });
            }
        };

        let lineage = subscription.lineage;
        let pulled = match (lineage.store, &self.play_store) {
            (Store::AppStore, _) => self.app_store.pull_and_apply(&lineage, None).await,
            (Store::PlayStore, Some(play_store)) => play_store.pull_and_apply(&lineage).await,
            (Store::PlayStore, None) | (Store::Paddle, _) => Err(Unanswered::StoreApiUnavailable),
        };
        Write::refresh(
            Some(lineage.store),
            Some(lineage.environment),
            pulled.map(Recorded::refreshed),
        )
    }
}
