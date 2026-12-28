use std::collections::{BTreeMap, BTreeSet};
use std::iter;
use std::sync::Arc;

use sync_core::declarations::fields::FieldKind;
use sync_core::declarations::identity::IdentityKind;
use sync_core::declarations::leaves::LeafBase;
use sync_core::declarations::registry::Registry;
use sync_core::declarations::types::TypeDecl;
use sync_core::id::{RecordId, ScopeRef};
use sync_core::json::{Json, ObjectBuilder};
use sync_core::record::{Born, Life, LifeState, Record, Register, Text};
use sync_core::seq::Serial;
use sync_core::stamp::Stamp;

use crate::errors::{FrameFault, Malformed, MalformedReason};
use crate::gestures::gesture::TextEdit;
use crate::model::intent::{Cmd, RecordDelta, ScopedPrediction};
use crate::model::references::RecordName;
use crate::views::view::Records;

// What a prediction does to its record. A put may leave the record as present as it is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PredictedKind {
    Create,
    Update,
    Remove,
    Put { present: Option<bool> },
    Write,
}

// One record as a command is expected to leave it: drawn on the device until the command's answer is in, and never sent. Unlike a change it names its record's id always, and may write what only a server writes: its fields, its texts and its serials.
#[derive(Clone, Debug, PartialEq)]
pub struct Prediction {
    kind: PredictedKind,
    name: RecordName,
    type_decl: Arc<TypeDecl>,
    fields: Vec<(Box<str>, Json)>,
    texts: Vec<(Box<str>, TextEdit)>,
    serials: Vec<(Box<str>, Serial)>,
}

impl Prediction {
    // A prediction in `scope` from the corpus's form of it. What the argument and the registry alone refuse is refused here.
    pub fn decode(
        registry: &Registry,
        scope: &ScopeRef,
        predicted: &Json,
    ) -> Result<Self, FrameFault> {
        let shape = FrameFault::shape;
        let read = ["f", "id", "op", "present", "t", "v", "x"];
        let members = predicted.as_object().filter(|members| members.holds_only(&read));
        let members = members.ok_or(shape(
            "args.opts.predict",
            "each an op, a type, an id, values, texts, serials and a presence",
        ))?;

        let declared = members.get("t").and_then(Json::as_str);
        let declared = declared.and_then(|type_name| registry.type_decl(type_name));
        let in_scope =
            declared.filter(|declared| Some(declared.scope()) == registry.scope_kind(scope));
        let type_decl = in_scope.ok_or(shape("args.opts.predict.t", "a type its scope holds"))?;
        let id = members.get("id").and_then(|id| RecordId::new(id).ok());
        let id = id.ok_or(shape("args.opts.predict.id", "a record id"))?;

        let identity = type_decl.identity().kind();
        let born = matches!(identity, IdentityKind::Minted | IdentityKind::Derived);
        let keyed_with_life = identity == IdentityKind::Keyed && type_decl.life();
        let present = match members.get("present") {
            Some(present) => {
                let no_presence = shape("args.opts.predict.present", "true or false");
                Some(present.as_bool().ok_or(no_presence)?)
            }
            None => None,
        };
        let kind = match (members.get("op").and_then(Json::as_str), present) {
            (Some("create"), None) if born => PredictedKind::Create,
            (Some("update"), None) if born => PredictedKind::Update,
            (Some("delete"), None) if born || keyed_with_life => PredictedKind::Remove,
            (Some("put"), present) if keyed_with_life => PredictedKind::Put { present },
            (Some("write"), None) if !type_decl.life() => PredictedKind::Write,
            (Some(_) | None, Some(_) | None) => {
                return Err(shape("args.opts.predict.op", "an op its type takes"));
            }
        };

        let no_values = shape(
            "args.opts.predict.f",
            "values, each of a lattice field of its type",
        );
        let given = match members.get("f") {
            Some(values) => values.as_object().ok_or(no_values.clone())?.members(),
            None => &[],
        };
        let mut fields = Vec::new();
        for (name, value) in given {
            let field = type_decl.field(name).filter(|field| field.kind().is_lattice());
            let field = field.ok_or(no_values.clone())?;

            let rounded =
                field.domain().map_or_else(|| value.clone(), |domain| domain.rounded(value));
            let leaves =
                registry.check_leaves(type_decl.leaves(), LeafBase::Field(field.id()), &rounded);
            leaves.map_err(|_| no_values.clone())?;
            fields.push((name.clone(), rounded));
        }

        let no_texts = shape(
            "args.opts.predict.x",
            "texts, each of a text field of its type",
        );
        let edited = match members.get("x") {
            Some(texts) => texts.as_object().ok_or(no_texts.clone())?.members(),
            None => &[],
        };
        let mut texts = Vec::new();
        for (name, edit) in edited {
            let field =
                type_decl.field(name).filter(|field| matches!(field.kind(), FieldKind::Text));
            let field = field.ok_or(no_texts.clone())?;

            let edit = TextEdit::decode(edit).ok_or(no_texts.clone())?;
            texts.push((Box::from(field.name()), edit));
        }

        let no_serials = shape(
            "args.opts.predict.v",
            "positive whole numbers, each of a serial field of its type",
        );
        let numbered = match members.get("v") {
            Some(serials) => serials.as_object().ok_or(no_serials.clone())?.members(),
            None => &[],
        };
        let mut serials = Vec::new();
        for (name, serial) in numbered {
            let field =
                type_decl.field(name).filter(|field| matches!(field.kind(), FieldKind::Serial(_)));
            let field = field.ok_or(no_serials.clone())?;

            let serial = Serial::parse(serial).ok_or(no_serials.clone())?;
            serials.push((Box::from(field.name()), serial));
        }

        Ok(Self {
            kind,
            name: RecordName::new(type_decl.name(), id),
            type_decl: Arc::clone(type_decl),
            fields,
            texts,
            serials,
        })
    }

    pub fn name(&self) -> &RecordName {
        &self.name
    }

    // The delta it draws at a stamp over the record as it is drawn. A record that is born keeps the birth it has, so one that is not drawn is only created.
    pub fn delta(
        &self,
        registry: &Registry,
        scope: &ScopeRef,
        records: &Records,
        stamp: Stamp,
    ) -> Result<RecordDelta, Malformed> {
        let current = records.drawn(&self.name);
        let current_born = current.and_then(|current| current.lattices().born().copied());
        let current_life = current.and_then(|current| current.lattices().life().copied());
        let absent = Malformed::new(MalformedReason::Absent);
        let is_born = matches!(
            self.type_decl.identity().kind(),
            IdentityKind::Minted | IdentityKind::Derived
        );
        let alive = Life::new(LifeState::Alive, stamp);
        let dead = Life::new(LifeState::Dead, stamp);

        let (born, life, over) = match self.kind {
            PredictedKind::Create => (Some(Born::new(stamp)), Some(alive), None),
            PredictedKind::Update => {
                current.ok_or(absent)?;
                (current_born, None, current)
            }
            // A death carries its life and its birth alone.
            PredictedKind::Remove => {
                if is_born && current.is_none() {
                    return Err(absent);
                }

                let name = self.name.clone();
                let life = Some(dead);
                return Ok(RecordDelta::new(
                    registry,
                    scope,
                    name,
                    current_born,
                    life,
                    &[],
                    &[],
                ));
            }
            PredictedKind::Put { present } => {
                if present.is_none() && current.is_none() {
                    return Err(absent);
                }

                let present_before = current_life.is_some_and(|life| life.is_alive());
                let life = match (present.unwrap_or(present_before), present_before) {
                    (true, false) => Some(alive),
                    (true, true) if self.type_decl.whole_put() => Some(alive),
                    (false, true) => Some(dead),
                    (true, true) | (false, false) => current_life,
                };
                (None, life, current)
            }
            PredictedKind::Write => (None, None, current),
        };

        let registers = self.fields.iter().filter_map(|(name, value)| {
            let field = self.type_decl.field(name)?;
            let held = over.and_then(|record: &Record| record.lattices().register(field));
            let differs = held.is_none_or(|held| held.value() != value);
            differs.then(|| (&**name, Register::new(value.clone(), stamp)))
        });
        let registers: Vec<(&str, Register)> = registers.collect();

        let confirmed = records.confirmed(&self.name);
        let texts = self.texts.iter().filter_map(|(name, edit)| {
            let field = self.type_decl.field(name)?;
            let shown = current.and_then(|record| record.text(field)).map_or("", Text::text);
            let head = confirmed.and_then(|record| record.text(field));
            Some((&**name, edit.write(shown, head)?))
        });
        let texts: Vec<_> = texts.collect();

        let serials = self.serials.iter().map(|(name, serial)| (&**name, *serial));
        let serials: Vec<(&str, Serial)> = serials.collect();

        let delta = RecordDelta::new(
            registry,
            scope,
            self.name.clone(),
            born,
            life,
            &registers,
            &texts,
        );
        Ok(delta.with_serials(&serials))
    }
}

// What a command that writes in several scopes is expected to leave in one of them, each record once.
#[derive(Clone, Debug, PartialEq)]
pub struct Projection {
    scope: ScopeRef,
    predictions: Vec<Prediction>,
}

impl Projection {
    pub fn scope(&self) -> &ScopeRef {
        &self.scope
    }

    pub fn names(&self) -> BTreeSet<RecordName> {
        self.predictions.iter().map(Prediction::name).cloned().collect()
    }

    // The deltas it draws at a stamp over the records of its scope as they are drawn.
    pub fn drawn(
        &self,
        registry: &Registry,
        records: &Records,
        stamp: Stamp,
    ) -> Result<ScopedPrediction, Malformed> {
        let predictions = self.predictions.iter();
        let deltas =
            predictions.map(|predicted| predicted.delta(registry, &self.scope, records, stamp));
        let deltas = deltas.collect::<Result<Vec<RecordDelta>, Malformed>>()?;

        Ok(ScopedPrediction::empty(self.scope.clone()).with_deltas(deltas))
    }
}

// The command a gesture calls, as the server will hear it, and what it is expected to leave until the server has answered: in the gesture's own scope alone, or scope by scope where the command writes in several.
#[derive(Clone, Debug, PartialEq)]
pub struct Command {
    cmd: Cmd,
    predictions: Vec<Prediction>,
    projections: Option<Vec<Projection>>,
}

impl Command {
    // The command a gesture's opts name, `cmd` beside `predict` or `scopedPredict`; none where they name none. A command the registry does not declare is left as it is, for admission to refuse.
    pub fn decode(
        registry: &Registry,
        scope: &ScopeRef,
        cmd: Option<&Json>,
        predict: Option<&Json>,
        scoped_predict: Option<&Json>,
    ) -> Result<Option<Self>, FrameFault> {
        let shape = FrameFault::shape;
        let Some(cmd) = cmd else {
            if predict.is_some() {
                return Err(shape("args.opts.predict", "a command it is predicted of"));
            }
            if scoped_predict.is_some() {
                return Err(shape(
                    "args.opts.scopedPredict",
                    "a command it is predicted of",
                ));
            }
            return Ok(None);
        };

        let no_cmd = shape("args.opts.cmd", "a name and arguments its registry reads");
        let members = cmd.as_object().filter(|members| members.holds_only(&["args", "name"]));
        let members = members.ok_or(no_cmd.clone())?;
        let name = members.get("name").and_then(Json::as_str).ok_or(no_cmd.clone())?;
        let args = members.get("args").ok_or(no_cmd.clone())?;

        let declared = registry.command_id(name).map(|id| registry.command(id));
        let args = match (declared, args.as_object()) {
            (Some(declared), Some(given)) => {
                let rounded = given.members().iter().fold(
                    ObjectBuilder::new(),
                    |rounded, (argument, value)| {
                        let domain = declared.argument(argument).and_then(|known| known.domain());
                        let value =
                            domain.map_or_else(|| value.clone(), |domain| domain.rounded(value));
                        rounded.json(argument, value)
                    },
                );
                let rounded = rounded.object();
                let leaves =
                    registry.check_leaves(declared.leaves(), LeafBase::Arguments, &rounded);
                leaves.map_err(|_| no_cmd)?;
                rounded
            }
            (Some(_) | None, Some(_) | None) => args.clone(),
        };

        let predicted = match predict {
            Some(predicted) => {
                let no_list = shape("args.opts.predict", "a list of predictions");
                predicted.as_array().ok_or(no_list)?
            }
            None => &[],
        };
        let predictions =
            predicted.iter().map(|predicted| Prediction::decode(registry, scope, predicted));
        let predictions = predictions.collect::<Result<Vec<Prediction>, FrameFault>>()?;

        let cmd = Cmd::new(registry, scope, name, args);
        let Some(declared) = declared.filter(|declared| declared.scoped_effects()) else {
            if scoped_predict.is_some() {
                let no_scopes = "no scopes: the command writes in its own alone";
                return Err(shape("args.opts.scopedPredict", no_scopes));
            }
            return Ok(Some(Self {
                cmd,
                predictions,
                projections: None,
            }));
        };

        // What such a command predicts in the gesture's scope alone is what it predicts there among its scopes. That scope is always one of them, and the first; the others follow by their names.
        let no_projection = shape(
            "args.opts.scopedPredict",
            "a list, each a scope the registry holds and its predictions, in place of any prediction in the gesture's scope alone",
        );
        let projected = match scoped_predict {
            Some(projected) => projected.as_array().ok_or(no_projection.clone())?,
            None => &[],
        };
        if !predictions.is_empty() && !projected.is_empty() {
            return Err(no_projection);
        }
        let mut own = predictions;
        let mut elsewhere: BTreeMap<ScopeRef, Vec<Prediction>> = BTreeMap::new();
        for projection in projected {
            let members = projection.as_object();
            let members = members.filter(|members| members.holds_only(&["changes", "scope"]));
            let members = members.ok_or(no_projection.clone())?;
            let target = members.get("scope").and_then(Json::as_str);
            let target = target.and_then(|target| ScopeRef::new(target).ok());
            let target = target.filter(|target| registry.scope_kind(target).is_some());
            let target = target.ok_or(no_projection.clone())?;
            let changes = members.get("changes").and_then(Json::as_array);
            let changes = changes.ok_or(no_projection.clone())?;

            let predicted =
                changes.iter().map(|change| Prediction::decode(registry, &target, change));
            let predicted = predicted.collect::<Result<Vec<Prediction>, FrameFault>>()?;
            match target == *scope {
                true => own.extend(predicted),
                false => elsewhere.entry(target).or_default().extend(predicted),
            }
        }
        let own = Projection {
            scope: scope.clone(),
            predictions: own,
        };
        let mut others: Vec<Projection> = elsewhere
            .into_iter()
            .map(|(scope, predictions)| Projection { scope, predictions })
            .collect();
        others.sort_by_key(|projection| projection.scope.to_string());
        let projections: Vec<Projection> = iter::once(own).chain(others).collect();

        for projection in &projections {
            let mut types = projection.predictions.iter().map(|predicted| &predicted.type_decl);
            if types.any(|type_decl| !declared.predicts().contains(&type_decl.id())) {
                let undeclared = "a type its command declares it predicts";
                return Err(shape("args.opts.scopedPredict.t", undeclared));
            }
            if projection.names().len() < projection.predictions.len() {
                let twice = "no record of a scope predicted twice";
                return Err(shape("args.opts.scopedPredict.id", twice));
            }
        }

        Ok(Some(Self {
            cmd,
            predictions: Vec::new(),
            projections: Some(projections),
        }))
    }

    pub fn cmd(&self) -> &Cmd {
        &self.cmd
    }

    // What it predicts in the gesture's own scope alone; nothing of a command that writes in several.
    pub fn predictions(&self) -> &[Prediction] {
        &self.predictions
    }

    // What it predicts scope by scope, the gesture's own first and there even where it predicts nothing; none of a command that writes in its own scope alone.
    pub fn projections(&self) -> Option<&[Projection]> {
        self.projections.as_deref()
    }
}
