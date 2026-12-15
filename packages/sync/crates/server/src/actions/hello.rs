use sync_core::clock::EpochMs;
use sync_core::id::{AccountId, ScopeKey, ScopePlace};
use sync_core::jcs::ObjectWriter;

use crate::envelope::{Answer, Envelope, Received};
use crate::errors::ActionFault;
use crate::ports::principal::Credentials;
use crate::ports::store::{ReadTransaction, Store};

// `GET /v1/sync/hello`: the versions served, and for an account what each product scope holds, read in
// one snapshot opened once the credential has resolved.
pub struct Hello<'a, S, C> {
    store: &'a S,
    credentials: &'a C,
}

impl<'a, S: Store, C: Credentials> Hello<'a, S, C> {
    pub fn new(store: &'a S, credentials: &'a C) -> Self {
        Self { store, credentials }
    }

    pub async fn run(
        &self,
        received: &Received<'_>,
        server_now: EpochMs,
    ) -> Result<Answer, ActionFault> {
        let registry = self.store.registry();
        let envelope = received.envelope(registry, self.credentials).await?;
        let mut snapshot = self.store.read().await?;
        let epoch = snapshot.find_epoch().await?;

        let principal = match envelope {
            Envelope::Served(principal) => principal,
            Envelope::Refused(code) => return Ok(Answer::refused(code, &epoch, server_now)),
        };

        let mut body = ObjectWriter::new();
        body.str_or_null("as", principal.account().map(AccountId::as_str));
        if registry.hello_names_composition() {
            body.str("composition", registry.name());
        }
        body.str("epoch", epoch.as_str());

        if let Some(account) = principal.account() {
            let products = registry.products();
            let scopes: Vec<ScopeKey> = products
                .iter()
                .map(|product| {
                    ScopeKey::named(&ScopePlace::Product {
                        account: account.clone(),
                        product: product.name().clone(),
                    })
                })
                .collect();

            let mut tallies = body.object("holdings");
            for (product, scope) in products.iter().zip(&scopes) {
                let Some(headline) = registry.headline_type(product.id()) else {
                    continue;
                };
                let tally = snapshot.tally_visible(scope, headline).await?;

                let mut tallied = tallies.object(product.name().as_str());
                tallied.count("count", tally.count());
                match tally.last_written_at() {
                    Some(at) => tallied.count("lastWrittenAt", at.get()),
                    None => tallied.null("lastWrittenAt"),
                }
            }

            let mut holds = body.object("holdsRecords");
            for (product, scope) in products.iter().zip(&scopes) {
                let primary_types = registry.primary_types(product.id());
                let held = snapshot.holds_visible(scope, &primary_types).await?;
                holds.bool(product.name().as_str(), held);
            }
        }

        body.count("minSchema", registry.min_version());
        body.count("schema", registry.version());
        body.count("serverTime", server_now.get());

        Ok(Answer::ok(body.finish()))
    }
}
