use crate::config::Settings;
use crate::models::qualified_name;
use crate::source::Exclusions;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::Path;

pub(crate) const ARCHITECTURE: &str = "architecture.forbidden-dependency";
pub(crate) const CLONES: &str = "design.duplicate-body";
pub(crate) const CONVENTIONS: &str = "errors.inconsistent-strategy";
pub(crate) const STRATEGY_DRIFT: &str = "errors.strategy-drift";
pub(crate) const NEW_CYCLE: &str = "architecture.new-component-cycle";
pub(crate) const NEW_HELPER: &str = "design.duplicate-new-helper";

pub(crate) fn is_history_rule(id: &str) -> bool {
    matches!(id, STRATEGY_DRIFT | NEW_CYCLE | NEW_HELPER)
}

pub(crate) fn is_project_rule(id: &str) -> bool {
    matches!(id, ARCHITECTURE | CLONES | CONVENTIONS) || is_history_rule(id)
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Relation {
    Include,
    DirectCall,
    FunctionReference,
    TypeUse,
}

impl Relation {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Include => "include",
            Self::DirectCall => "direct_call",
            Self::FunctionReference => "function_reference",
            Self::TypeUse => "type_use",
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Architecture {
    pub components: Vec<Component>,
    pub forbidden_edges: Vec<Forbidden>,
    pub cycle_kinds: BTreeSet<Relation>,
    pub adapters: Vec<String>,
}

impl Architecture {
    pub fn is_empty(&self) -> bool {
        self.components.is_empty()
            && self.forbidden_edges.is_empty()
            && self.cycle_kinds.is_empty()
            && self.adapters.is_empty()
    }

    pub fn compile(&self) -> Result<ArchitecturePaths, String> {
        let mut names = BTreeSet::new();
        let mut components = Vec::new();
        for component in &self.components {
            if component.name.trim().is_empty()
                || !names.insert(component.name.as_str())
                || component.paths.is_empty()
            {
                return Err("architecture components require unique names and paths".into());
            }
            components.push(Exclusions::new(&component.paths)?);
        }
        for edge in &self.forbidden_edges {
            if !names.contains(edge.from.as_str())
                || !names.contains(edge.to.as_str())
                || edge.from == edge.to
                || edge.kinds.is_empty()
            {
                return Err(
                    "each forbidden edge requires two distinct components and kinds".into(),
                );
            }
        }
        Ok(ArchitecturePaths {
            components,
            adapters: Exclusions::new(&self.adapters)?,
        })
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Component {
    pub name: String,
    pub paths: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Forbidden {
    pub from: String,
    pub to: String,
    pub kinds: BTreeSet<Relation>,
}

#[derive(Debug)]
pub(crate) struct ArchitecturePaths {
    pub components: Vec<Exclusions>,
    pub adapters: Exclusions,
}

impl ArchitecturePaths {
    pub fn component(&self, path: &Path) -> Result<Option<usize>, ()> {
        let mut matches = self
            .components
            .iter()
            .enumerate()
            .filter(|(_, paths)| paths.includes(path));
        let first = matches.next().map(|(index, _)| index);
        if matches.next().is_some() {
            return Err(());
        }
        Ok(first)
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Errors {
    pub families: Vec<Family>,
    pub min_peer_functions: usize,
    pub min_dominant_ratio: f64,
    pub min_known_ratio: f64,
}

impl Default for Errors {
    fn default() -> Self {
        Self {
            families: Vec::new(),
            min_peer_functions: 6,
            min_dominant_ratio: 0.8,
            min_known_ratio: 0.6,
        }
    }
}

impl Errors {
    pub fn is_empty(&self) -> bool {
        let defaults = Self::default();
        self.families.is_empty()
            && self.min_peer_functions == defaults.min_peer_functions
            && self.min_dominant_ratio == defaults.min_dominant_ratio
            && self.min_known_ratio == defaults.min_known_ratio
    }

    pub fn compile(&self) -> Result<Vec<FamilyPaths>, String> {
        let mut names = BTreeSet::new();
        if self.min_peer_functions == 0
            || !(self.min_dominant_ratio > 0.5 && self.min_dominant_ratio <= 1.0)
            || !(self.min_known_ratio > 0.0 && self.min_known_ratio <= 1.0)
        {
            return Err("invalid error convention thresholds".into());
        }
        let mut families = Vec::new();
        for family in &self.families {
            if family.name.trim().is_empty()
                || !names.insert(family.name.as_str())
                || family.paths.is_empty()
                || family.operations.is_empty()
            {
                return Err("error families require unique names, paths and operations".into());
            }
            let operations = family
                .operations
                .iter()
                .map(|name| {
                    qualified_name(name)
                        .map(str::to_owned)
                        .ok_or_else(|| format!("invalid error family operation {name:?}"))
                })
                .collect::<Result<_, _>>()?;
            families.push(FamilyPaths {
                paths: Exclusions::with_descendant_prefixes(&family.paths)?,
                adapters: Exclusions::new(&family.adapters)?,
                operations,
            });
        }
        Ok(families)
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Family {
    pub name: String,
    pub paths: Vec<String>,
    pub operations: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub adapters: Vec<String>,
}

#[derive(Debug)]
pub(crate) struct FamilyPaths {
    pub paths: Exclusions,
    pub adapters: Exclusions,
    pub operations: BTreeSet<String>,
}

#[derive(Clone, Copy)]
pub(crate) struct Enabled {
    pub architecture: bool,
    pub clones: bool,
    pub conventions: bool,
    pub new_helper: bool,
    pub strategy_drift: bool,
}

impl Enabled {
    pub fn new(settings: &Settings) -> Self {
        let rules = &settings.active.rules;
        let architecture = &settings.active.architecture;
        let new_cycle = rules.contains_key(NEW_CYCLE)
            && architecture.components.len() > 1
            && !architecture.cycle_kinds.is_empty();
        let new_helper = rules.contains_key(NEW_HELPER);
        let strategy_drift = rules.contains_key(STRATEGY_DRIFT) && !settings.families.is_empty();
        Self {
            architecture: rules.contains_key(ARCHITECTURE) || new_cycle,
            clones: rules.contains_key(CLONES) || new_helper,
            conventions: (rules.contains_key(CONVENTIONS) && !settings.families.is_empty())
                || strategy_drift,
            new_helper,
            strategy_drift,
        }
    }

    pub fn for_path(self, settings: &Settings, path: &Path) -> Self {
        let production = !settings.gtest_paths.includes(path);
        let conventions = self.conventions
            && production
            && settings
                .families
                .iter()
                .any(|family| family.paths.includes(path) && !family.adapters.includes(path));
        Self {
            conventions,
            clones: self.clones && production,
            new_helper: self.new_helper && production,
            strategy_drift: self.strategy_drift && conventions,
            ..self
        }
    }

    pub fn any(self) -> bool {
        self.architecture || self.clones || self.conventions
    }
}
