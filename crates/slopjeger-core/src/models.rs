//! Return contracts for selected function declarations.
use crate::frontend::lookup::{canonical_type, SelectedCall, Signature};
use std::collections::{btree_map::Entry, BTreeMap};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Contract {
    Expected,
    Optional,
    Status { success: i32 },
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
    ConflictingContracts(Signature),
}

#[derive(Debug, Default)]
pub struct Registry {
    configured: BTreeMap<Signature, Contract>,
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

fn normalize(signature: &Signature) -> Option<Signature> {
    let name = signature.name.strip_prefix("::").unwrap_or(&signature.name);
    if name
        .split("::")
        .any(|part| !crate::frontend::lookup::plain_identifier(part))
    {
        return None;
    }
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
