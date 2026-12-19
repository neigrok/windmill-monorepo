use std::cmp::Ordering;
use std::collections::BTreeMap;

use crate::declarations::fields::{FieldDecl, FieldKind};
use crate::delta::Delta;
use crate::errors::{ForeignDeclaration, JoinError};
use crate::record::{Born, Fields, Life, Record, Register};

// Each join is the maximum of a total order, with the absent element as bottom.
pub trait Lattice {
    type Element;

    // Greater wins the join. Equal holds only between equal elements.
    fn compare(&self, a: &Self::Element, b: &Self::Element) -> Ordering;

    fn join<'e>(
        &self,
        a: Option<&'e Self::Element>,
        b: Option<&'e Self::Element>,
    ) -> Option<&'e Self::Element> {
        let (Some(a), Some(b)) = (a, b) else {
            return a.or(b);
        };

        match self.compare(a, b) {
            Ordering::Less => Some(b),
            Ordering::Equal | Ordering::Greater => Some(a),
        }
    }
}

// The greater stamp, then the bytewise-greater jcs(value).
pub struct LwwLattice;

impl Lattice for LwwLattice {
    type Element = Register;

    fn compare(&self, a: &Register, b: &Register) -> Ordering {
        a.stamp().cmp(&b.stamp()).then_with(|| a.compare_values(b))
    }
}

// fww, const and time: the smaller stamp, then the bytewise-smaller jcs(value).
pub struct FwwLattice;

impl Lattice for FwwLattice {
    type Element = Register;

    fn compare(&self, a: &Register, b: &Register) -> Ordering {
        b.stamp().cmp(&a.stamp()).then_with(|| b.compare_values(a))
    }
}

// The higher rank, then as lww, so a value never reverts to a lower rank.
pub struct RankedLattice<'r> {
    ranks: &'r BTreeMap<Box<str>, i64>,
}

impl<'r> RankedLattice<'r> {
    pub fn new(ranks: &'r BTreeMap<Box<str>, i64>) -> Self {
        Self { ranks }
    }

    pub fn rank(&self, register: &Register) -> Option<i64> {
        register.value().as_str().and_then(|value| self.ranks.get(value)).copied()
    }
}

impl Lattice for RankedLattice<'_> {
    type Element = Register;

    fn compare(&self, a: &Register, b: &Register) -> Ordering {
        let by_rank = self.rank(a).cmp(&self.rank(b));
        by_rank.then_with(|| LwwLattice.compare(a, b))
    }
}

// The lattice a field's registers join by, chosen by its kind; a text or serial field has none.
pub enum RegisterLattice<'r> {
    Lww,
    Fww,
    Ranked(RankedLattice<'r>),
}

impl<'r> RegisterLattice<'r> {
    pub fn new(kind: &'r FieldKind) -> Option<Self> {
        match kind {
            FieldKind::Lww => Some(Self::Lww),
            FieldKind::Ranked(ranks) => Some(Self::Ranked(RankedLattice::new(ranks))),
            FieldKind::Fww | FieldKind::Const | FieldKind::Time => Some(Self::Fww),
            FieldKind::Serial(_) | FieldKind::Text => None,
        }
    }
}

impl Lattice for RegisterLattice<'_> {
    type Element = Register;

    fn compare(&self, a: &Register, b: &Register) -> Ordering {
        match self {
            Self::Lww => LwwLattice.compare(a, b),
            Self::Fww => FwwLattice.compare(a, b),
            Self::Ranked(ranked) => ranked.compare(a, b),
        }
    }
}

// The greater stamp, then the alive one.
pub struct LifeLattice;

impl Lattice for LifeLattice {
    type Element = Life;

    fn compare(&self, a: &Life, b: &Life) -> Ordering {
        a.stamp().cmp(&b.stamp()).then_with(|| a.is_alive().cmp(&b.is_alive()))
    }
}

// The smaller stamp.
pub struct BornLattice;

impl Lattice for BornLattice {
    type Element = Born;

    fn compare(&self, a: &Born, b: &Born) -> Ordering {
        b.cmp(a)
    }
}

// joinRecord of a record and a delta of its declaration: the delta's parts that win and change it.
pub struct Joined<'a> {
    before: &'a Record,
    life: Option<&'a Life>,
    born: Option<&'a Born>,
    registers: Fields<&'a Register>,
}

impl<'a> Joined<'a> {
    pub fn new(before: &'a Record, delta: &'a Delta) -> Result<Self, JoinError> {
        let record_type = before.type_decl();
        let delta_type = delta.type_decl();
        if record_type.registry_fingerprint() != delta_type.registry_fingerprint() {
            let foreign = ForeignDeclaration::new(
                record_type.name(),
                record_type.registry_fingerprint(),
                delta_type.registry_fingerprint(),
            );
            return Err(JoinError::ForeignRegistry(Box::new(foreign)));
        }

        if record_type.id() != delta_type.id() {
            return Err(JoinError::OtherType {
                record: record_type.name().into(),
                delta: delta_type.name().into(),
            });
        }

        let held = before.lattices();
        let sent = delta.lattices();
        let life = LifeLattice.join(held.life(), sent.life());
        let born = BornLattice.join(held.born(), sent.born());

        let mut registers = Fields::new();
        for (field, register) in sent.registers() {
            let Some(lattice) = RegisterLattice::new(field.kind()) else {
                unreachable!("a register is held only for a lattice field");
            };

            let stored = held.register(field);
            let joined = lattice.join(stored, Some(register));
            if let Some(joined) = joined.filter(|joined| stored != Some(*joined)) {
                registers.insert(field.id(), joined);
            }
        }

        Ok(Self {
            before,
            life: life.filter(|life| held.life() != Some(*life)),
            born: born.filter(|born| held.born() != Some(*born)),
            registers,
        })
    }

    pub fn before(&self) -> &'a Record {
        self.before
    }

    pub fn registers(&self) -> impl Iterator<Item = (&FieldDecl, &'a Register)> {
        let registers = self.registers.iter(self.before.type_decl());
        registers.map(|(field, register)| (field, *register))
    }

    pub fn after(&self) -> Record {
        self.before.clone().with_joined(self.life, self.born, &self.registers)
    }
}

#[cfg(test)]
mod tests {
    use std::fmt::Debug;
    use std::thread;

    use proptest::option;
    use proptest::prelude::*;
    use proptest::sample::select;
    use proptest::strategy::BoxedStrategy;
    use proptest::test_runner::{Config, RngAlgorithm, TestRng, TestRunner};

    use super::*;
    use crate::declarations::registry::Registry;
    use crate::json::Json;
    use crate::limits::JSON_MAX_DEPTH;
    use crate::number::Number;
    use crate::record::{Lattices, LifeState};
    use crate::stamp::{Actor, Stamp};

    // Two ms and two actors make four stamps, so two elements tie on the stamp one time in four.
    fn stamps() -> BoxedStrategy<Stamp> {
        let actors = select(vec!["r_aaaaaaaaaaaa", "r_bbbbbbbbbbbb"]);
        (1..=2_u64, actors)
            .prop_map(|(ms, actor)| Stamp::new(ms, 0, Actor::new(actor).unwrap()).unwrap())
            .boxed()
    }

    fn values() -> BoxedStrategy<Json> {
        select(vec![
            Json::Null,
            Json::Bool(true),
            Json::Number(Number::from(1_u32)),
            Json::Number(Number::from(10_u32)),
            Json::String("Big task".into()),
            Json::String("Small task".into()),
        ])
        .boxed()
    }

    fn ranked_values() -> BoxedStrategy<Json> {
        select(vec!["draft", "review", "done", "dropped"])
            .prop_map(|value| Json::String(value.into()))
            .boxed()
    }

    fn registers(values: BoxedStrategy<Json>) -> BoxedStrategy<Register> {
        (values, stamps()).prop_map(|(value, stamp)| Register::new(value, stamp)).boxed()
    }

    fn lives() -> BoxedStrategy<Life> {
        let states = select(vec![LifeState::Alive, LifeState::Dead]);
        (states, stamps()).prop_map(|(state, stamp)| Life::new(state, stamp)).boxed()
    }

    // The three laws for one lattice over a thousand cases, the absent element among the elements.
    fn assert_lattice_laws<L>(lattice: &L, elements: BoxedStrategy<L::Element>)
    where
        L: Lattice,
        L::Element: Clone + Debug + PartialEq,
    {
        let element = option::weighted(0.9, elements);
        let triples = (element.clone(), element.clone(), element);
        let rng = TestRng::deterministic_rng(RngAlgorithm::ChaCha);
        let mut runner = TestRunner::new_with_rng(Config::with_cases(1_000), rng);

        let outcome = runner.run(&triples, |(a, b, c)| {
            let a = a.as_ref();
            let b = b.as_ref();
            let c = c.as_ref();

            prop_assert_eq!(lattice.join(a, b), lattice.join(b, a));
            prop_assert_eq!(lattice.join(a, a), a);

            let left = lattice.join(lattice.join(a, b), c);
            let right = lattice.join(a, lattice.join(b, c));
            prop_assert_eq!(left, right);
            Ok(())
        });

        outcome.unwrap();
    }

    fn task_registry() -> Registry {
        let document = Json::parse(
            br#"{
                "registry": "mini", "version": 1, "minVersion": 1, "products": {"p": {}}, "commands": [],
                "types": [
                    {"type": "task", "scope": "product:p", "identity": "minted", "idSpace": "global",
                     "idPattern": "^[a-z0-9]{8}$", "mint": {"prefix": "", "alphabet": "abcdefgh", "length": 8},
                     "life": true, "revivable": false, "deadRows": "spent", "origins": ["replica"],
                     "fields": {
                        "title": {"kind": "lww", "writer": "client"},
                        "owner": {"kind": "fww", "writer": "client"},
                        "origin": {"kind": "const", "writer": "client"},
                        "due": {"kind": "time", "writer": "client"},
                        "stage": {"kind": "ranked", "writer": "client",
                                  "rank": {"draft": 0, "review": 1, "done": 2, "dropped": 2}},
                        "notes": {"kind": "text", "writer": "client", "unit": "bytes", "max": 100}
                     }},
                    {"type": "pin", "scope": "product:p", "identity": "keyed", "idPattern": "^p[0-9]$",
                     "life": false, "origins": ["replica"], "fields": {"done": {"kind": "lww", "writer": "client"}}}
                ]
            }"#,
        )
        .unwrap();

        Registry::load(&document).unwrap()
    }

    #[test]
    fn lww_is_associative_commutative_and_idempotent() {
        assert_lattice_laws(&LwwLattice, registers(values()));
    }

    #[test]
    fn fww_is_associative_commutative_and_idempotent() {
        assert_lattice_laws(&FwwLattice, registers(values()));
    }

    #[test]
    fn ranked_is_associative_commutative_and_idempotent() {
        let ranks = BTreeMap::from([
            (Box::from("draft"), 0),
            (Box::from("review"), 1),
            (Box::from("done"), 2),
            (Box::from("dropped"), 2),
        ]);

        assert_lattice_laws(&RankedLattice::new(&ranks), registers(ranked_values()));
    }

    #[test]
    fn life_is_associative_commutative_and_idempotent() {
        assert_lattice_laws(&LifeLattice, lives());
    }

    #[test]
    fn born_is_associative_commutative_and_idempotent() {
        assert_lattice_laws(&BornLattice, stamps().prop_map(Born::new).boxed());
    }

    #[test]
    fn lww_keeps_the_later_write_and_the_greater_value_and_fww_the_earlier_and_the_smaller() {
        let actor = Actor::new("r_aaaaaaaaaaaa").unwrap();
        let earlier = Stamp::new(1_000, 0, actor).unwrap();
        let later = Stamp::new(2_000, 0, actor).unwrap();
        let register = |value: &str, stamp| Register::new(Json::String(value.into()), stamp);
        let original = register("Original task", earlier);
        let renamed = register("Renamed task", later);
        let big = register("Big task", earlier);
        let small = register("Small task", earlier);

        let lww = [
            LwwLattice.join(Some(&original), Some(&renamed)),
            LwwLattice.join(Some(&big), Some(&small)),
        ];
        let fww = [
            FwwLattice.join(Some(&original), Some(&renamed)),
            FwwLattice.join(Some(&big), Some(&small)),
        ];

        assert_eq!(lww, [Some(&renamed), Some(&small)]);
        assert_eq!(fww, [Some(&original), Some(&big)]);
    }

    #[test]
    fn records_join_associatively_commutatively_and_idempotently() {
        let registry = task_registry();
        let task = registry.type_decl("task").unwrap();

        let lattices = (
            option::weighted(0.9, lives()),
            option::weighted(0.9, stamps().prop_map(Born::new)),
            option::weighted(0.9, registers(values())),
            option::weighted(0.9, registers(values())),
            option::weighted(0.9, registers(values())),
            option::weighted(0.9, registers(values())),
            option::weighted(0.9, registers(ranked_values())),
        )
            .prop_map(move |(life, born, title, owner, origin, due, stage)| {
                let mut lattices = Lattices::new(task);
                if let Some(life) = life {
                    lattices = lattices.with_life(life).unwrap();
                }

                if let Some(born) = born {
                    lattices = lattices.with_born(born).unwrap();
                }

                let names = ["title", "owner", "origin", "due", "stage"];
                let registers = [title, owner, origin, due, stage];
                for (name, register) in names.into_iter().zip(registers) {
                    if let Some(register) = register {
                        lattices =
                            lattices.with_register(task.field(name).unwrap(), register).unwrap();
                    }
                }

                lattices
            });
        let triples = (lattices.clone(), lattices.clone(), lattices);
        let rng = TestRng::deterministic_rng(RngAlgorithm::ChaCha);
        let mut runner = TestRunner::new_with_rng(Config::with_cases(1_000), rng);

        let outcome = runner.run(&triples, |(a, b, c)| {
            let join = |x: &Lattices, y: &Lattices| {
                let record = Record::new(x.clone());
                let delta = Delta::new(y.clone());
                let joined = Joined::new(&record, &delta).unwrap();
                joined.after().lattices().clone()
            };

            prop_assert_eq!(join(&a, &b), join(&b, &a));
            prop_assert_eq!(join(&a, &a), a.clone());
            prop_assert_eq!(join(&join(&a, &b), &c), join(&a, &join(&b, &c)));
            Ok(())
        });

        outcome.unwrap();
    }

    #[test]
    fn a_join_holds_only_the_parts_the_delta_wins_and_changes() {
        let registry = task_registry();
        let task = registry.type_decl("task").unwrap();
        let before = Json::parse(concat!(
            r#"{"born":"1000:0:r_aaaaaaaaaaaa","life":["alive","1000:0:r_aaaaaaaaaaaa"],"#,
            r#""f":{"title":["Original task","2000:0:r_aaaaaaaaaaaa"],"stage":["done","1000:0:r_aaaaaaaaaaaa"]}}"#,
        ).as_bytes())
        .unwrap();
        let delta = Json::parse(concat!(
            r#"{"born":"2000:0:r_aaaaaaaaaaaa","life":["alive","1000:0:r_aaaaaaaaaaaa"],"f":{"#,
            r#""title":["Renamed task","1000:0:r_aaaaaaaaaaaa"],"owner":["John Doe","2000:0:r_aaaaaaaaaaaa"],"#,
            r#""stage":["draft","2000:0:r_aaaaaaaaaaaa"]}}"#,
        ).as_bytes())
        .unwrap();
        let after = concat!(
            r#"{"born":"1000:0:r_aaaaaaaaaaaa","f":{"owner":["John Doe","2000:0:r_aaaaaaaaaaaa"],"#,
            r#""stage":["done","1000:0:r_aaaaaaaaaaaa"],"title":["Original task","2000:0:r_aaaaaaaaaaaa"]},"#,
            r#""life":["alive","1000:0:r_aaaaaaaaaaaa"]}"#,
        );

        let before = Record::decode(task, &before).unwrap();
        let delta = Delta::decode(task, &delta).unwrap();
        let joined = Joined::new(&before, &delta).unwrap();

        let changed: Vec<&str> = joined.registers().map(|(field, _)| field.name()).collect();
        assert_eq!(changed, ["owner"]);
        assert_eq!(joined.after().encode().as_str(), after);
    }

    #[test]
    fn a_delta_joins_a_record_of_its_own_type_in_whichever_load_of_its_registry() {
        let registry = task_registry();
        let second_load = task_registry();
        let next_version = Json::parse(
            br#"{
                "registry": "mini", "version": 2, "minVersion": 1, "products": {"p": {}}, "commands": [],
                "types": [
                    {"type": "task", "scope": "product:p", "identity": "minted", "idSpace": "global",
                     "idPattern": "^[a-z0-9]{8}$", "mint": {"prefix": "", "alphabet": "abcdefgh", "length": 8},
                     "life": true, "revivable": false, "deadRows": "spent", "origins": ["replica"],
                     "fields": {"title": {"kind": "lww", "writer": "client"}}}
                ]
            }"#,
        )
        .unwrap();
        let other_registry = Registry::load(&next_version).unwrap();
        let task = registry.type_decl("task").unwrap();

        let record = Record::new(Lattices::new(task));
        let deltas = [
            Delta::new(Lattices::new(second_load.type_decl("task").unwrap())),
            Delta::new(Lattices::new(registry.type_decl("pin").unwrap())),
            Delta::new(Lattices::new(other_registry.type_decl("task").unwrap())),
        ];
        let joins: Vec<Result<(), String>> = deltas
            .iter()
            .map(|delta| Joined::new(&record, delta).map(|_| ()).map_err(|error| error.to_string()))
            .collect();

        assert_eq!(
            joins,
            [
                Ok(()),
                Err("a delta of the type pin joins no record of the type task".into()),
                Err(format!(
                    "the record of the type task is of the registry {} and the delta of {}",
                    registry.fingerprint(),
                    other_registry.fingerprint()
                )),
            ]
        );
    }

    #[test]
    fn a_join_of_values_nested_as_deep_as_json_allows_fits_a_two_mib_thread() {
        let thread = thread::Builder::new().stack_size(2 * 1024 * 1024).spawn(|| {
            let registry = task_registry();
            let task = registry.type_decl("task").unwrap();
            let depth = JSON_MAX_DEPTH - 3;
            let record = |leaf: &str| {
                let value = format!("{}{leaf}{}", "[".repeat(depth), "]".repeat(depth));
                format!(r#"{{"f":{{"title":[{value},"5:0:r_aaaaaaaaaaaa"]}}}}"#)
            };

            let before =
                Record::decode(task, &Json::parse(record("1").as_bytes()).unwrap()).unwrap();
            let equal = Delta::decode(task, &Json::parse(record("1").as_bytes()).unwrap()).unwrap();
            let greater =
                Delta::decode(task, &Json::parse(record("2").as_bytes()).unwrap()).unwrap();

            let unchanged = Joined::new(&before, &equal).unwrap();
            let changed = Joined::new(&before, &greater).unwrap();
            let changes = [&unchanged, &changed].map(|joined| joined.registers().count());
            let after = changed.after().encode();

            assert_eq!(changes, [0, 1]);
            assert_eq!(after.as_str(), record("2"));
        });

        thread.unwrap().join().unwrap();
    }
}
