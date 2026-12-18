use std::collections::BTreeMap;

use sync_core::clock::EpochMs;
use sync_core::declarations::registry::Registry;
use sync_core::id::{AccountId, ProductId};
use sync_core::jcs::{Canonical, ObjectWriter};
use sync_core::limits::{ACCOUNT_ID_BYTES, ByteCount};
use sync_core::number::Number;

use crate::ports::store::{Epoch, Tally};

// What a hello tells an account of one product scope: a visible primary row there, and its headline's tally.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Holding {
    holds_records: bool,
    tally: Option<Tally>,
}

impl Holding {
    pub fn new(holds_records: bool, tally: Option<Tally>) -> Self {
        Self {
            holds_records,
            tally,
        }
    }

    pub fn holds_records(&self) -> bool {
        self.holds_records
    }

    pub fn tally(&self) -> Option<Tally> {
        self.tally
    }
}

// A hello's `200`: the versions the registry serves, and to an account what each product scope of it holds.
#[derive(Clone, Debug, PartialEq)]
pub struct HelloAnswer(Canonical);

impl HelloAnswer {
    // Served as an account, told the holding of every product the registry declares, in the registry's order.
    pub fn new(
        registry: &Registry,
        epoch: &Epoch,
        server_now: EpochMs,
        account: &AccountId,
        holdings: &BTreeMap<ProductId, Holding>,
    ) -> Self {
        let named_holdings: Vec<(&str, &Holding)> = registry
            .products()
            .iter()
            .map(|product| {
                let Some(holding) = holdings.get(&product.id()) else {
                    unreachable!("a hello reads a holding of every product its registry declares");
                };
                (product.name().as_str(), holding)
            })
            .collect();

        let mut body = ObjectWriter::new();
        body.str("as", account.as_str());
        if registry.hello_names_composition() {
            body.str("composition", registry.name());
        }
        body.str("epoch", epoch.as_str());

        let mut tallies = body.object("holdings");
        for (product, holding) in &named_holdings {
            let Some(tally) = holding.tally() else {
                continue;
            };

            let mut tallied = tallies.object(product);
            tallied.count("count", tally.count());
            match tally.last_written_at() {
                Some(at) => tallied.count("lastWrittenAt", at.get()),
                None => tallied.null("lastWrittenAt"),
            }
        }

        let mut holds = body.object("holdsRecords");
        for (product, holding) in &named_holdings {
            holds.bool(product, holding.holds_records());
        }

        body.count("minSchema", registry.min_version());
        body.count("schema", registry.version());
        body.count("serverTime", server_now.get());
        Self(body.finish())
    }

    // Served as no one: the versions, and nothing any product scope holds.
    pub fn anonymous(registry: &Registry, epoch: &Epoch, server_now: EpochMs) -> Self {
        let mut body = ObjectWriter::new();
        body.null("as");
        if registry.hello_names_composition() {
            body.str("composition", registry.name());
        }
        body.str("epoch", epoch.as_str());

        body.count("minSchema", registry.min_version());
        body.count("schema", registry.version());
        body.count("serverTime", server_now.get());
        Self(body.finish())
    }

    // The longest `200` the registry's hello answers: every member at its widest, `false` the longer bool.
    pub fn widest(registry: &Registry) -> Self {
        let Ok(account) = AccountId::new(&"a".repeat(ACCOUNT_ID_BYTES.get())) else {
            unreachable!(
                "an account id of ACCOUNT_ID_BYTES letters is one the account service issues"
            );
        };
        let Ok(epoch) = Epoch::new(&"e".repeat(Epoch::MAX_BYTES)) else {
            unreachable!("an epoch of MAX_BYTES letters is one D-18 allows");
        };

        let widest_tally = Tally::new(Number::MAX_SAFE_COUNT, Some(EpochMs::LAST));
        let holdings = registry
            .products()
            .iter()
            .map(|product| {
                let headline = registry.headline_type(product.id());
                let holding = Holding::new(false, headline.map(|_| widest_tally));
                (product.id(), holding)
            })
            .collect();

        Self::new(registry, &epoch, EpochMs::LAST, &account, &holdings)
    }

    pub fn bytes(&self) -> ByteCount {
        ByteCount::new(self.0.as_str().len())
    }

    pub fn into_canonical(self) -> Canonical {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use sync_core::json::Json;

    use super::*;

    #[test]
    fn an_account_is_told_what_each_product_scope_holds_and_the_widest_answer_measures_every_member_at_its_widest()
     {
        let document = include_bytes!("../../../../api-contract/sync/probe.registry.json");
        let registry = Registry::load(&Json::parse(document).unwrap()).unwrap();
        let probe = registry.product_id("probe").unwrap();

        let epoch = Epoch::new("Epoch one").unwrap();
        let server_now = EpochMs::new(1_000_000).unwrap();
        let john = AccountId::new("John Doe").unwrap();

        let tally = Tally::new(20, Some(EpochMs::new(3_000).unwrap()));
        let holdings = BTreeMap::from([(probe, Holding::new(true, Some(tally)))]);

        let served = HelloAnswer::new(&registry, &epoch, server_now, &john, &holdings);
        let anonymous = HelloAnswer::anonymous(&registry, &epoch, server_now);
        let widest = HelloAnswer::widest(&registry);

        let widest_count = "9007199254740991";
        let account = "a".repeat(64);
        let widest_epoch = "e".repeat(64);
        let texts = [
            r#"{"as":"John Doe","epoch":"Epoch one","holdings":{"probe":{"count":20,"lastWrittenAt":3000}},"holdsRecords":{"probe":true},"minSchema":2,"schema":6,"serverTime":1000000}"#.to_string(),
            r#"{"as":null,"epoch":"Epoch one","minSchema":2,"schema":6,"serverTime":1000000}"#.to_string(),
            format!(
                r#"{{"as":"{account}","epoch":"{widest_epoch}","holdings":{{"probe":{{"count":{widest_count},"lastWrittenAt":{widest_count}}}}},"holdsRecords":{{"probe":false}},"minSchema":2,"schema":6,"serverTime":{widest_count}}}"#
            ),
        ];
        assert_eq!(
            [served, anonymous, widest].map(|answer| answer.into_canonical().into_string()),
            texts
        );
    }
}
