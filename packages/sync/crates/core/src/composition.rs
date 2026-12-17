use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::Read;
use std::path::Path;

use crate::declarations::names::Name;
use crate::declarations::registry::Registry;
use crate::errors::CompositionError;
use crate::json::{Json, Object};
use crate::number::Number;

// A deployment's composition: the registries its manifest names, joined under one name and version.
#[derive(Clone, Debug, PartialEq)]
pub struct Composition {
    name: Box<str>,
    members: Box<[Box<str>]>,
    registry: Registry,
}

impl Composition {
    const MANIFEST: &str = "composition.json";
    const REGISTRY_SUFFIX: &str = ".registry.json";
    pub const MAX_FILE_BYTES: u64 = 1_048_576;

    // The edge: `composition.json` in `directory` and each registry document it names beside it.
    pub fn load(directory: &Path) -> Result<Self, CompositionError> {
        let manifest = Composition::read_document(&directory.join(Self::MANIFEST))?;

        let listed = manifest.get("registries").and_then(Json::as_array).unwrap_or_default();
        let files = listed
            .iter()
            .filter_map(Json::as_str)
            .filter(|file| Composition::is_registry_file(file));
        let mut documents = BTreeMap::new();
        for file in files {
            let document = Composition::read_document(&directory.join(file))?;
            documents.insert(Box::from(file), document);
        }

        Composition::new(&manifest, &documents)
    }

    // The JSON document at `path`, read no further than MAX_FILE_BYTES.
    pub fn read_document(path: &Path) -> Result<Json, CompositionError> {
        let mut bytes = Vec::new();
        let read = File::open(path)
            .and_then(|file| file.take(Self::MAX_FILE_BYTES + 1).read_to_end(&mut bytes));
        if let Err(error) = read {
            return Err(CompositionError::Unreadable {
                path: path.to_path_buf(),
                kind: error.kind(),
            });
        }
        if bytes.len() as u64 > Self::MAX_FILE_BYTES {
            return Err(CompositionError::TooLarge {
                path: path.to_path_buf(),
                limit: Self::MAX_FILE_BYTES,
            });
        }

        Json::parse(&bytes).map_err(|error| CompositionError::NotJson {
            path: path.to_path_buf(),
            error,
        })
    }

    // The reference's composeRegistry: each member loads alone, they share one interval and repeat no name.
    pub fn new(
        manifest: &Json,
        documents: &BTreeMap<Box<str>, Json>,
    ) -> Result<Self, CompositionError> {
        let Some(manifest_object) = manifest.as_object() else {
            return Err(CompositionError::ManifestNotObject(manifest.kind()));
        };
        let manifest_members: Box<[Box<str>]> =
            manifest_object.members().iter().map(|(key, _)| key.clone()).collect();
        if *manifest_members != [Box::from("composition"), Box::from("registries")] {
            return Err(CompositionError::ManifestMembers(manifest_members));
        }
        let declared_name = manifest.get("composition").unwrap_or(&Json::Null);
        let Some(name) = declared_name.as_str().filter(|name| Name::Registry.admits(name)) else {
            return Err(CompositionError::CompositionName(declared_name.clone()));
        };
        let declared_list = manifest.get("registries").unwrap_or(&Json::Null);
        let Some(listed) = declared_list.as_array().filter(|files| !files.is_empty()) else {
            return Err(CompositionError::RegistryList(declared_list.clone()));
        };

        let mut members: Vec<Box<str>> = Vec::with_capacity(listed.len());
        let mut shared_version: Option<u64> = None;
        let mut shared_min_version: Option<u64> = None;
        let mut products = BTreeMap::new();
        let mut type_names = BTreeSet::new();
        let mut types = Vec::new();
        let mut command_names = BTreeSet::new();
        let mut commands = Vec::new();
        for file in listed {
            let Some(file) = file.as_str().filter(|file| Composition::is_registry_file(file))
            else {
                return Err(CompositionError::RegistryFileName(file.clone()));
            };
            if members.iter().any(|member| **member == *file) {
                return Err(CompositionError::RepeatedRegistry(file.into()));
            }
            let Some(document) = documents.get(file) else {
                return Err(CompositionError::MissingRegistry(file.into()));
            };
            members.push(file.into());

            let member = Registry::load(document).map_err(|error| CompositionError::Member {
                file: file.into(),
                error,
            })?;
            let version = *shared_version.get_or_insert(member.version());
            let min_version = *shared_min_version.get_or_insert(member.min_version());
            if member.version() != version || member.min_version() != min_version {
                return Err(CompositionError::VersionsDisagree {
                    file: file.into(),
                    version: member.version(),
                    min_version: member.min_version(),
                    shared_version: version,
                    shared_min_version: min_version,
                });
            }

            let declared_products = document.get("products").and_then(Json::as_object);
            for (product, product_document) in
                declared_products.iter().flat_map(|declared| declared.members().iter())
            {
                if products.insert(product.clone(), product_document.clone()).is_some() {
                    return Err(CompositionError::RepeatedProduct(product.clone()));
                }
            }

            for declared in document.get("types").and_then(Json::as_array).unwrap_or_default() {
                let type_name = declared.get("type").and_then(Json::as_str).unwrap_or_default();
                if !type_names.insert(type_name) {
                    return Err(CompositionError::RepeatedType(type_name.into()));
                }
                types.push(declared.clone());
            }

            for declared in document.get("commands").and_then(Json::as_array).unwrap_or_default() {
                let command_name = declared.get("name").and_then(Json::as_str).unwrap_or_default();
                if !command_names.insert(command_name) {
                    return Err(CompositionError::RepeatedCommand(command_name.into()));
                }
                commands.push(declared.clone());
            }
        }

        let version = shared_version.and_then(|version| Number::new(version as f64).ok());
        let Some(version) = version else {
            unreachable!("a composition lists a registry, whose version is a safe integer");
        };
        let min_version =
            shared_min_version.and_then(|min_version| Number::new(min_version as f64).ok());
        let Some(min_version) = min_version else {
            unreachable!("a composition lists a registry, whose minVersion is a safe integer");
        };

        let joined = Json::Object(Object::new(BTreeMap::from([
            (Box::from("registry"), Json::String(name.into())),
            (Box::from("version"), Json::Number(version)),
            (Box::from("minVersion"), Json::Number(min_version)),
            (Box::from("products"), Json::Object(Object::new(products))),
            (Box::from("types"), Json::Array(types.into_boxed_slice())),
            (
                Box::from("commands"),
                Json::Array(commands.into_boxed_slice()),
            ),
        ])));
        let registry = Registry::load(&joined).map_err(CompositionError::Joined)?;

        Ok(Self {
            name: name.into(),
            members: members.into_boxed_slice(),
            registry,
        })
    }

    pub fn is_registry_file(file: &str) -> bool {
        file.strip_suffix(Self::REGISTRY_SUFFIX).is_some_and(|stem| Name::Registry.admits(stem))
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn members(&self) -> &[Box<str>] {
        &self.members
    }

    pub fn registry(&self) -> &Registry {
        &self.registry
    }

    pub fn version(&self) -> u64 {
        self.registry.version()
    }

    pub fn min_version(&self) -> u64 {
        self.registry.min_version()
    }
}

#[cfg(test)]
mod tests {
    use std::{env, fs, process};

    use super::*;

    #[test]
    fn registries_that_disagree_on_their_versions_are_refused_with_both_intervals() {
        let manifest = Json::parse(br#"{"composition": "both", "registries": ["alpha.registry.json", "beta.registry.json"]}"#).unwrap();

        let alpha = Json::parse(br#"{"registry": "alpha", "version": 3, "minVersion": 2, "products": {"alpha": {}}, "types": [], "commands": []}"#).unwrap();
        let beta = Json::parse(br#"{"registry": "beta", "version": 3, "minVersion": 2, "products": {"beta": {}}, "types": [], "commands": []}"#).unwrap();
        let later_beta = Json::parse(br#"{"registry": "beta", "version": 4, "minVersion": 2, "products": {"beta": {}}, "types": [], "commands": []}"#).unwrap();

        let shared_versions = BTreeMap::from([
            ("alpha.registry.json".into(), alpha.clone()),
            ("beta.registry.json".into(), beta),
        ]);
        let split_versions = BTreeMap::from([
            ("alpha.registry.json".into(), alpha),
            ("beta.registry.json".into(), later_beta),
        ]);

        let joined = Composition::new(&manifest, &shared_versions).unwrap();
        let refused = Composition::new(&manifest, &split_versions).err();

        let products: Vec<&str> =
            joined.registry().products().iter().map(|product| product.name().as_str()).collect();
        assert_eq!(
            (joined.name(), joined.version(), joined.min_version()),
            ("both", 3, 2)
        );
        assert_eq!(products, ["alpha", "beta"]);
        assert_eq!(
            refused,
            Some(CompositionError::VersionsDisagree {
                file: "beta.registry.json".into(),
                version: 4,
                min_version: 2,
                shared_version: 3,
                shared_min_version: 2,
            })
        );
    }

    #[test]
    fn a_document_is_read_up_to_its_byte_bound_and_one_byte_past_it_is_refused() {
        let directory = env::temp_dir().join(format!("sync-core-bound-{}", process::id()));
        fs::create_dir_all(&directory).unwrap();

        let at_bound = directory.join("at-bound.json");
        fs::write(&at_bound, " ".repeat(1_048_574) + "{}").unwrap();
        let past_bound = directory.join("past-bound.json");
        fs::write(&past_bound, " ".repeat(1_048_575) + "{}").unwrap();

        let read = [&at_bound, &past_bound].map(|path| Composition::read_document(path));
        fs::remove_dir_all(&directory).unwrap();

        assert_eq!(
            read,
            [
                Ok(Json::parse(b"{}").unwrap()),
                Err(CompositionError::TooLarge {
                    path: past_bound,
                    limit: 1_048_576
                }),
            ]
        );
    }

    #[test]
    fn a_listed_file_that_is_no_registry_file_is_refused_by_its_name() {
        let names = [r#""notes.json""#, r#""../alpha.registry.json""#];

        let refusals = names.map(|name| {
            let text = format!(r#"{{"composition": "both", "registries": [{name}]}}"#);
            Composition::new(&Json::parse(text.as_bytes()).unwrap(), &BTreeMap::new()).err()
        });

        assert_eq!(
            refusals,
            [
                Some(CompositionError::RegistryFileName(Json::String(
                    "notes.json".into()
                ))),
                Some(CompositionError::RegistryFileName(Json::String(
                    "../alpha.registry.json".into()
                ))),
            ]
        );
    }
}
