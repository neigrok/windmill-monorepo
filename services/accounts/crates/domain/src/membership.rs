use crate::account::AccountId;
use crate::ai_pass::PassPlan;
use crate::clock::EpochMillis;

// Whether a purchase was made with money or in Apple's sandbox, which costs its buyer nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Environment {
    Production,
    Sandbox,
}

impl Environment {
    pub fn parse(name: &str) -> Option<Self> {
        [Self::Production, Self::Sandbox].into_iter().find(|each| each.name() == name)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Production => "production",
            Self::Sandbox => "sandbox",
        }
    }
}

// Who sells Windmill One.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Store {
    AppStore,
    PlayStore,
    Paddle,
}

impl Store {
    pub const ALL: [Self; 3] = [Self::AppStore, Self::PlayStore, Self::Paddle];

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|store| store.name() == name)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::AppStore => "app_store",
            Self::PlayStore => "play_store",
            Self::Paddle => "paddle",
        }
    }

    // Where a customer manages what the store sold them, for a store that sells and has such a page.
    pub fn manage_page(self) -> Option<&'static str> {
        match self {
            Self::AppStore => Some("https://apps.apple.com/account/subscriptions"),
            Self::PlayStore | Self::Paddle => None,
        }
    }

    // No surface holds a checkout of Paddle's.
    pub fn is_purchasable(self) -> bool {
        match self {
            Self::AppStore | Self::PlayStore => true,
            Self::Paddle => false,
        }
    }
}

// One account's hold on Windmill One, copied as the subscriptions' ledger last stated it. Access goes by the two instants.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entitlement {
    account: AccountId,
    production_until: Option<EpochMillis>,
    sandbox_until: Option<EpochMillis>,
    // The ledger's own words in JSON, for a surface to show.
    statement: String,
    // The event they came with.
    seq: i64,
}

impl Entitlement {
    pub fn new(
        account: AccountId,
        production_until: Option<EpochMillis>,
        sandbox_until: Option<EpochMillis>,
        statement: String,
        seq: i64,
    ) -> Self {
        Self {
            account,
            production_until,
            sandbox_until,
            statement,
            seq,
        }
    }

    pub fn account(&self) -> AccountId {
        self.account
    }

    pub fn production_until(&self) -> Option<EpochMillis> {
        self.production_until
    }

    pub fn sandbox_until(&self) -> Option<EpochMillis> {
        self.sandbox_until
    }

    pub fn statement(&self) -> &str {
        &self.statement
    }

    pub fn seq(&self) -> i64 {
        self.seq
    }

    pub fn grants(&self, environment: Environment, now: EpochMillis) -> bool {
        let until = match environment {
            Environment::Production => self.production_until,
            Environment::Sandbox => self.sandbox_until,
        };
        until.is_some_and(|until| now < until)
    }
}

// An account's standing at one instant. It lapses with nothing running, and asks no other service.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Standing {
    is_owner: bool,
    entitlement: Option<Entitlement>,
    has_production: bool,
    has_sandbox: bool,
}

impl Standing {
    pub fn new(is_owner: bool, entitlement: Option<Entitlement>, now: EpochMillis) -> Self {
        let grants = |environment| {
            let entitlement = entitlement.as_ref();
            entitlement.is_some_and(|entitlement| entitlement.grants(environment, now))
        };

        Self {
            is_owner,
            has_production: grants(Environment::Production),
            has_sandbox: grants(Environment::Sandbox),
            entitlement,
        }
    }

    pub fn entitlement(&self) -> Option<&Entitlement> {
        self.entitlement.as_ref()
    }

    pub fn has_windmill_one(&self) -> bool {
        self.is_owner || self.has_production || self.has_sandbox
    }

    // An owner's costs nobody anything, and neither does what was bought in the sandbox alone.
    pub fn pass_plan(&self) -> PassPlan {
        if self.is_owner || (self.has_sandbox && !self.has_production) {
            return PassPlan::OwnerGranted;
        }
        if self.has_production {
            return PassPlan::One;
        }
        PassPlan::None
    }

    // Sandbox only while it alone grants, so that a subscription that can still charge is never hidden behind it.
    pub fn shown(&self, has_live_production: bool) -> Environment {
        if self.has_sandbox && !self.has_production && !has_live_production {
            return Environment::Sandbox;
        }
        Environment::Production
    }
}

// Where Windmill One may be bought now. Every store is closed until it is named.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PaidLine(Vec<Store>);

impl PaidLine {
    // What a month of it funds in the AI service, by that service's own table.
    pub const AI_ALLOWANCE_USD: &str = "7.00";

    // None where a name is no store that a surface can sell through.
    pub fn parse(listed: &str) -> Option<Self> {
        let names: Vec<&str> =
            listed.split(',').map(str::trim).filter(|name| !name.is_empty()).collect();
        let stores: Vec<Store> = Store::ALL
            .into_iter()
            .filter(|store| store.is_purchasable() && names.contains(&store.name()))
            .collect();

        let is_known = names.iter().all(|name| stores.iter().any(|store| store.name() == *name));
        is_known.then_some(Self(stores))
    }

    // Nobody is offered a second subscription, or one beside a purchase on its way.
    pub fn offered(
        &self,
        standing: &Standing,
        has_live: bool,
        is_purchase_waiting: bool,
    ) -> &[Store] {
        if standing.has_windmill_one() || has_live || is_purchase_waiting {
            return &[];
        }
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;

    #[test]
    fn a_standing_lapses_with_the_clock_and_never_hides_what_can_still_charge() {
        let now = EpochMillis::new(1_000);
        let standing = |is_owner, production: Option<i64>, sandbox: Option<i64>| {
            let entitlement = Entitlement::new(
                AccountId::new(Uuid::from_u128(1)),
                production.map(EpochMillis::new),
                sandbox.map(EpochMillis::new),
                String::new(),
                1,
            );
            Standing::new(is_owner, Some(entitlement), now)
        };
        let read = |standing: Standing| (standing.has_windmill_one(), standing.shown(false));

        assert_eq!(
            read(Standing::new(false, None, now)),
            (false, Environment::Production)
        );
        assert_eq!(
            read(standing(false, Some(1_001), None)),
            (true, Environment::Production)
        );
        assert_eq!(
            read(standing(false, Some(1_000), None)),
            (false, Environment::Production)
        );
        assert_eq!(
            read(standing(false, None, Some(1_001))),
            (true, Environment::Sandbox)
        );
        assert_eq!(
            read(standing(false, Some(1_001), Some(1_001))),
            (true, Environment::Production)
        );
        assert_eq!(
            read(standing(true, None, None)),
            (true, Environment::Production)
        );
        assert_eq!(
            standing(false, None, Some(1_001)).shown(true),
            Environment::Production
        );
    }

    #[test]
    fn a_store_is_offered_only_where_it_is_open_and_nothing_is_held_or_on_its_way() {
        let line = PaidLine::parse(" play_store, app_store ").unwrap();
        let nobody = Standing::new(false, None, EpochMillis::new(0));
        let owner = Standing::new(true, None, EpochMillis::new(0));

        assert_eq!(
            line.offered(&nobody, false, false),
            [Store::AppStore, Store::PlayStore]
        );
        assert_eq!(line.offered(&nobody, true, false), []);
        assert_eq!(line.offered(&nobody, false, true), []);
        assert_eq!(line.offered(&owner, false, false), []);
        assert_eq!(PaidLine::parse(""), Some(PaidLine::default()));
        assert_eq!(PaidLine::parse("app_store,paddle"), None);
    }
}
