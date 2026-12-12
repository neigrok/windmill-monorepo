use crate::declarations::names::{Name, Names};
use crate::declarations::pattern::{Matcher, Pattern};
use crate::declarations::reader::Members;
use crate::errors::{RegistryError, ValueFault, Violation};
use crate::id::{DeriveRule, MintRecipe, SeedRule, TypeId};
use crate::json::Json;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IdentityKind {
    Minted,
    Derived,
    Keyed,
    Singleton,
}

// D-8: how a type's records get their ids, each identity holding the ids it accepts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Identity {
    Minted {
        space: IdSpace,
        mint: MintRecipe,
        seed_rule: Option<SeedRule>,
        pattern: Pattern,
    },
    Derived {
        space: IdSpace,
        mint: MintRecipe,
        rule: DeriveRule,
        ids: ScalarIds,
    },
    Keyed {
        space: IdSpace,
        key: IdRule,
    },
    Singleton {
        id: Box<str>,
        pattern: Pattern,
    },
}

// The ids a type declares through exactly one of idPattern, idDomain and key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IdRule {
    Scalar(ScalarIds),
    Ref(TypeId),
    Tuple(Box<[KeyPart]>),
}

// String ids: those a pattern matches, or any text of 1 to max chars without NUL.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScalarIds {
    Pattern(Pattern),
    Domain { max_chars: u64 },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyPart {
    name: Box<str>,
    target: TypeId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IdSpace {
    Scope,
    Global,
}

impl IdentityKind {
    pub fn new(members: &Members<'_>) -> Result<Self, RegistryError> {
        match members.required_string("identity")? {
            "minted" => Ok(Self::Minted),
            "derived" => Ok(Self::Derived),
            "keyed" => Ok(Self::Keyed),
            "singleton" => Ok(Self::Singleton),
            other => Err(RegistryError::new(
                &members.within("identity"),
                Violation::NotOneOf(other.into(), "minted, derived, keyed or singleton"),
            )),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Minted => "minted",
            Self::Derived => "derived",
            Self::Keyed => "keyed",
            Self::Singleton => "singleton",
        }
    }

    pub fn is_born(self) -> bool {
        match self {
            Self::Minted | Self::Derived => true,
            Self::Keyed | Self::Singleton => false,
        }
    }
}

impl Identity {
    // The identity a type declares: every id member read for its shape, then each used only where its identity reads it.
    pub fn new(members: &Members<'_>, names: &Names<'_>) -> Result<Self, RegistryError> {
        let place = members.place();
        let kind = IdentityKind::new(members)?;
        let rule = IdRule::new(members, names)?;
        let space = IdSpace::new(members)?;

        let mint = match members.get("mint") {
            None => None,
            Some(mint) => {
                let declared = ["prefix", "alphabet", "length"];
                let members = Members::new(mint, &members.within("mint"), &declared)?;
                let prefix = members.required_string("prefix")?;
                let alphabet = members.required_string("alphabet")?;
                let Some(length) = members.count("length", 1)? else {
                    let violation = Violation::MissingMember("length".into());
                    return Err(RegistryError::new(members.place(), violation));
                };

                let mint = MintRecipe::new(prefix, alphabet, length)
                    .map_err(|error| RegistryError::new(members.place(), Violation::Id(error)))?;
                Some(mint)
            }
        };
        if let Some(mint) = &mint
            && let IdRule::Scalar(ids) = &rule
        {
            ids.check_mint(mint, &members.within("mint"))?;
        }

        let seed_rule = match members.get("seeded") {
            None => None,
            Some(seeded) => {
                let declared = ["seedMax", "ordinalMax"];
                let members = Members::new(seeded, &members.within("seeded"), &declared)?;
                let Some(seed_max) = members.count("seedMax", 1)? else {
                    let violation = Violation::MissingMember("seedMax".into());
                    return Err(RegistryError::new(members.place(), violation));
                };
                let Some(ordinal_max) = members.count("ordinalMax", 1)? else {
                    let violation = Violation::MissingMember("ordinalMax".into());
                    return Err(RegistryError::new(members.place(), violation));
                };

                let seed_max = usize::try_from(seed_max).unwrap_or(usize::MAX);
                let rule = SeedRule::new(seed_max, ordinal_max)
                    .map_err(|error| RegistryError::new(members.place(), Violation::Id(error)))?;
                Some(rule)
            }
        };

        let fallback = match members.get("derive") {
            None => None,
            Some(derive) => {
                let members = Members::new(derive, &members.within("derive"), &["fallback"])?;
                Some(members.name("fallback", Name::Fallback)?)
            }
        };

        if kind != IdentityKind::Singleton && members.has("singletonId") {
            let violation = Violation::MemberOnlyFor {
                member: "singletonId",
                identity: "singleton",
            };
            return Err(RegistryError::new(place, violation));
        }

        match (kind, rule) {
            (IdentityKind::Minted, IdRule::Scalar(ScalarIds::Pattern(pattern))) => {
                let Some(space) = space else {
                    let violation = Violation::MissingMember("idSpace".into());
                    return Err(RegistryError::new(place, violation));
                };
                let Some(mint) = mint else {
                    let violation = Violation::MissingMember("mint".into());
                    return Err(RegistryError::new(place, violation));
                };

                Ok(Self::Minted {
                    space,
                    mint,
                    seed_rule,
                    pattern,
                })
            }
            (IdentityKind::Derived, IdRule::Scalar(ids)) => {
                let Some(space) = space else {
                    let violation = Violation::MissingMember("idSpace".into());
                    return Err(RegistryError::new(place, violation));
                };
                if matches!(ids, ScalarIds::Domain { .. }) && space != IdSpace::Scope {
                    return Err(RegistryError::new(place, Violation::IdDomainGlobal));
                }
                let Some(mint) = mint else {
                    let violation = Violation::MissingMember("mint".into());
                    return Err(RegistryError::new(place, violation));
                };
                let Some(fallback) = fallback else {
                    let violation = Violation::MissingMember("derive".into());
                    return Err(RegistryError::new(place, violation));
                };

                let derive_place = members.within("derive");
                let fallback_chars = fallback.chars().count() as u64;
                if let Some(max_chars) =
                    ids.max_chars().filter(|&max_chars| fallback_chars > max_chars)
                {
                    let violation = Violation::FallbackBeyondDomain {
                        fallback_chars,
                        max_chars,
                    };
                    return Err(RegistryError::new(&derive_place, violation));
                }
                let bound = ids
                    .max_chars()
                    .map(|max_chars| usize::try_from(max_chars).unwrap_or(usize::MAX));
                let rule = DeriveRule::new(fallback, bound)
                    .map_err(|error| RegistryError::new(&derive_place, Violation::Id(error)))?;

                Ok(Self::Derived {
                    space,
                    mint,
                    rule,
                    ids,
                })
            }
            (IdentityKind::Keyed, key) => {
                let domain = matches!(key, IdRule::Scalar(ScalarIds::Domain { .. }));
                if domain && space.is_some_and(|space| space != IdSpace::Scope) {
                    return Err(RegistryError::new(place, Violation::IdDomainGlobal));
                }

                Ok(Self::Keyed {
                    space: space.unwrap_or(IdSpace::Scope),
                    key,
                })
            }
            (IdentityKind::Singleton, IdRule::Scalar(ScalarIds::Pattern(pattern))) => {
                let Some(id) = members.string("singletonId")? else {
                    let violation = Violation::MissingMember("singletonId".into());
                    return Err(RegistryError::new(place, violation));
                };

                Ok(Self::Singleton {
                    id: id.into(),
                    pattern,
                })
            }
            (
                IdentityKind::Minted | IdentityKind::Singleton,
                IdRule::Scalar(ScalarIds::Domain { .. }),
            ) => Err(RegistryError::new(
                place,
                Violation::IdDomainIdentity(kind.name()),
            )),
            (
                IdentityKind::Minted | IdentityKind::Derived | IdentityKind::Singleton,
                IdRule::Ref(_) | IdRule::Tuple(_),
            ) => {
                let violation = Violation::MemberOnlyFor {
                    member: "key",
                    identity: "keyed",
                };
                Err(RegistryError::new(place, violation))
            }
        }
    }

    pub fn kind(&self) -> IdentityKind {
        match self {
            Self::Minted { .. } => IdentityKind::Minted,
            Self::Derived { .. } => IdentityKind::Derived,
            Self::Keyed { .. } => IdentityKind::Keyed,
            Self::Singleton { .. } => IdentityKind::Singleton,
        }
    }

    pub fn name(&self) -> &'static str {
        self.kind().name()
    }

    pub fn is_born(&self) -> bool {
        self.kind().is_born()
    }

    pub fn space(&self) -> IdSpace {
        match self {
            Self::Minted { space, .. }
            | Self::Derived { space, .. }
            | Self::Keyed { space, .. } => *space,
            Self::Singleton { .. } => IdSpace::Scope,
        }
    }

    pub fn mint(&self) -> Option<&MintRecipe> {
        match self {
            Self::Minted { mint, .. } | Self::Derived { mint, .. } => Some(mint),
            Self::Keyed { .. } | Self::Singleton { .. } => None,
        }
    }

    // The types a keyed type's ids are made of, which its key leads to.
    pub fn key_targets(&self) -> Vec<TypeId> {
        match self {
            Self::Keyed {
                key: IdRule::Ref(target),
                ..
            } => vec![*target],
            Self::Keyed {
                key: IdRule::Tuple(parts),
                ..
            } => parts.iter().map(KeyPart::target).collect(),
            Self::Minted { .. }
            | Self::Derived { .. }
            | Self::Keyed {
                key: IdRule::Scalar(_),
                ..
            }
            | Self::Singleton { .. } => Vec::new(),
        }
    }
}

impl IdRule {
    pub fn new(members: &Members<'_>, names: &Names<'_>) -> Result<Self, RegistryError> {
        let declared: Vec<&'static str> = ["idPattern", "idDomain", "key"]
            .into_iter()
            .filter(|member| members.has(member))
            .collect();
        if declared.len() != 1 {
            let violation = Violation::IdDefinitions(declared.into_boxed_slice());
            return Err(RegistryError::new(members.place(), violation));
        }

        if let Some(pattern) = members.pattern("idPattern")? {
            return Ok(Self::Scalar(ScalarIds::Pattern(pattern)));
        }
        if let Some(domain) = members.get("idDomain") {
            let domain = Members::new(
                domain,
                &members.within("idDomain"),
                &["type", "unit", "min", "max"],
            )?;
            let shape = domain.required_string("type")?;
            let unit = domain.required_string("unit")?;
            let min = domain.required("min")?;
            let from_one = min.as_number().and_then(|min| min.safe_integer()) == Some(1);
            if shape != "string" || unit != "chars" || !from_one {
                let violation = Violation::IdDomainShape {
                    shape: shape.into(),
                    unit: unit.into(),
                    min: min.clone(),
                };
                return Err(RegistryError::new(domain.place(), violation));
            }
            let Some(max_chars) = domain.count("max", 1)? else {
                return Err(RegistryError::new(
                    domain.place(),
                    Violation::MissingMember("max".into()),
                ));
            };
            return Ok(Self::Scalar(ScalarIds::Domain { max_chars }));
        }

        let key = Members::new(
            members.required("key")?,
            &members.within("key"),
            &["ref", "tuple"],
        )?;
        if let Some(target) = key.string("ref")? {
            if key.has("tuple") {
                return Err(RegistryError::new(key.place(), Violation::KeyRefAndTuple));
            }
            return Ok(Self::Ref(names.type_id(target, &key.within("ref"))?));
        }
        let Some(parts) = key.array("tuple")? else {
            return Err(RegistryError::new(
                key.place(),
                Violation::MissingMember("ref or tuple".into()),
            ));
        };
        if parts.len() < 2 {
            let violation = Violation::TooFew {
                length: parts.len(),
                least: 2,
            };
            return Err(RegistryError::new(&key.within("tuple"), violation));
        }

        let mut tuple = Vec::with_capacity(parts.len());
        for (index, part) in parts.iter().enumerate() {
            let part = Members::new(
                part,
                &format!("{}[{index}]", key.within("tuple")),
                &["name", "ref"],
            )?;
            let name = part.name("name", Name::Member)?;
            let target = names.type_id(part.name("ref", Name::Member)?, &part.within("ref"))?;
            tuple.push(KeyPart::new(name, target));
        }
        Ok(Self::Tuple(tuple.into_boxed_slice()))
    }
}

impl ScalarIds {
    pub fn max_chars(&self) -> Option<u64> {
        match self {
            Self::Pattern(_) => None,
            Self::Domain { max_chars } => Some(*max_chars),
        }
    }

    pub fn check(&self, id: &Json) -> Result<(), ValueFault> {
        match self {
            Self::Pattern(pattern) => pattern.check_id(id),
            Self::Domain { max_chars } => {
                let Json::String(text) = id else {
                    return Err(ValueFault::NotAStringId(id.kind()));
                };
                if text.contains('\0') {
                    return Err(ValueFault::NulInId);
                }
                let length = text.chars().count() as u64;
                if !(1..=*max_chars).contains(&length) {
                    let max_chars = *max_chars;
                    return Err(ValueFault::IdLength { length, max_chars });
                }
                Ok(())
            }
        }
    }

    // D-8: a mint draws ids these accept, by length against a domain or by a run against a pattern.
    pub fn check_mint(&self, mint: &MintRecipe, place: &str) -> Result<(), RegistryError> {
        match self {
            Self::Domain { max_chars } => {
                let prefix_chars = mint.prefix().chars().count() as u64;
                let id_chars = prefix_chars.saturating_add(mint.length());
                if id_chars > *max_chars {
                    let max_chars = *max_chars;
                    let violation = Violation::MintBeyondDomain {
                        id_chars,
                        max_chars,
                    };
                    return Err(RegistryError::new(place, violation));
                }
                Ok(())
            }
            Self::Pattern(pattern) => {
                let mut matcher = Matcher::new(pattern);
                for &drawn in mint.alphabet() {
                    matcher.restart();
                    matcher.feed(mint.prefix());
                    matcher.feed_repeated(drawn.encode_utf8(&mut [0; 4]), mint.length());
                    if !matcher.accepts() {
                        let violation = Violation::MintOffPattern {
                            drawn,
                            pattern: pattern.source().into(),
                        };
                        return Err(RegistryError::new(place, violation));
                    }
                }
                Ok(())
            }
        }
    }
}

impl KeyPart {
    pub fn new(name: &str, target: TypeId) -> Self {
        Self {
            name: name.into(),
            target,
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn target(&self) -> TypeId {
        self.target
    }
}

impl IdSpace {
    pub fn new(members: &Members<'_>) -> Result<Option<Self>, RegistryError> {
        match members.string("idSpace")? {
            None => Ok(None),
            Some("scope") => Ok(Some(Self::Scope)),
            Some("global") => Ok(Some(Self::Global)),
            Some(other) => Err(RegistryError::new(
                &members.within("idSpace"),
                Violation::NotOneOf(other.into(), "scope or global"),
            )),
        }
    }
}
