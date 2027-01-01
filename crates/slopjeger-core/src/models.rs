//! Models for selected external function and container contracts.
pub(crate) mod containers;

use crate::frontend::lookup::{canonical_type, SelectedCall, Signature};
use std::collections::{btree_map::Entry, BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Contract {
    Expected,
    Optional,
    Status { success: i32 },
    Logging,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provenance {
    StandardLibrary,
    Configured,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Model {
    pub contract: Contract,
    pub provenance: Provenance,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModelError {
    InvalidSignature(Signature),
    InvalidStatus(Signature),
    InvalidLogging(Signature),
    ConflictingContracts(Signature),
}

#[derive(Debug, Default)]
pub struct Registry {
    configured: BTreeMap<Signature, Contract>,
    logging_names: BTreeSet<String>,
    domain_exceptions: BTreeSet<String>,
    exception_boundaries: BTreeSet<String>,
}

impl Registry {
    pub fn new(
        entries: impl IntoIterator<Item = (Signature, Contract)>,
    ) -> Result<Self, ModelError> {
        let mut registry = Self::default();
        for (signature, contract) in entries {
            let normalized =
                normalize(&signature).ok_or(ModelError::InvalidSignature(signature))?;
            if let Contract::Status { success } = contract {
                let valid = matches!(normalized.result.as_str(), "int" | "int const")
                    || matches!(normalized.result.as_str(), "bool" | "bool const")
                        && matches!(success, 0 | 1);
                if !valid {
                    return Err(ModelError::InvalidStatus(normalized));
                }
            }
            if contract == Contract::Logging {
                if normalized.result != "void" {
                    return Err(ModelError::InvalidLogging(normalized));
                }
                registry.logging_names.insert(normalized.name.clone());
            }
            match registry.configured.entry(normalized) {
                Entry::Occupied(entry) if *entry.get() != contract => {
                    return Err(ModelError::ConflictingContracts(entry.key().clone()));
                }
                Entry::Occupied(_) => {}
                Entry::Vacant(entry) => {
                    entry.insert(contract);
                }
            }
        }
        Ok(registry)
    }

    pub(crate) fn with_exceptions(
        mut self,
        types: &[String],
        boundaries: &[String],
    ) -> Result<Self, String> {
        let names = |entries: &[String]| -> Result<BTreeSet<String>, String> {
            entries
                .iter()
                .map(|name| {
                    qualified_name(name)
                        .map(str::to_owned)
                        .ok_or_else(|| format!("invalid exception model name {name:?}"))
                })
                .collect()
        };
        self.domain_exceptions = names(types)?;
        self.exception_boundaries = names(boundaries)?;
        Ok(self)
    }

    pub(crate) fn is_domain_exception(&self, name: &str) -> bool {
        self.domain_exceptions.contains(name)
    }

    pub(crate) fn has_domain_exceptions(&self) -> bool {
        !self.domain_exceptions.is_empty()
    }

    pub(crate) fn is_exception_boundary(&self, name: &str) -> bool {
        self.exception_boundaries.contains(name)
    }

    pub(crate) fn is_configured_logger(&self, name: &str) -> bool {
        self.logging_names.contains(name)
    }

    pub fn classify(&self, call: &SelectedCall) -> Option<Model> {
        self.classify_signature(&call.declaration.signature)
    }

    pub(crate) fn classify_signature(&self, signature: &Signature) -> Option<Model> {
        if let Some(&contract) = self.configured.get(signature) {
            return Some(Model {
                contract,
                provenance: Provenance::Configured,
            });
        }
        Some(Model {
            contract: standard_contract(&signature.result)?,
            provenance: Provenance::StandardLibrary,
        })
    }
}

pub(crate) fn standard_contract(result: &str) -> Option<Contract> {
    let result = result.strip_suffix(" const").unwrap_or(result);
    if result.starts_with("std::expected<") && result.ends_with('>') {
        Some(Contract::Expected)
    } else if result.starts_with("std::optional<") && result.ends_with('>') {
        Some(Contract::Optional)
    } else {
        None
    }
}

pub(crate) fn qualified_name(name: &str) -> Option<&str> {
    let name = name.strip_prefix("::").unwrap_or(name);
    name.split("::")
        .all(crate::frontend::lookup::plain_identifier)
        .then_some(name)
}

fn normalize(signature: &Signature) -> Option<Signature> {
    let name = qualified_name(&signature.name)?;
    let mut parameters = signature
        .parameters
        .iter()
        .map(|ty| canonical_type(ty, true))
        .collect::<Option<Vec<_>>>()?;
    if matches!(parameters.as_slice(), [only] if only == "void") {
        parameters.clear();
    } else if parameters.iter().any(|ty| ty == "void") {
        return None;
    }
    Some(Signature {
        name: name.to_owned(),
        parameters,
        result: canonical_type(&signature.result, false)?,
    })
}
