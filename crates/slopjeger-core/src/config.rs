use crate::frontend::{lookup::Signature, preprocess::Context};
use crate::models::{Contract, Registry};
use crate::project::policy::{Architecture, ArchitecturePaths, Errors, FamilyPaths};
use crate::rules;
use crate::source::Exclusions;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::PathBuf;

pub const POLICY_FILE_BYTES: u64 = 1_000_000;
pub const MAX_FILE_BYTES: u64 = u32::MAX as u64 - 1;
pub const MAX_WORKERS: usize = 32;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Profile {
    Minimal,
    #[default]
    Default,
    Strict,
}

impl std::str::FromStr for Profile {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "minimal" => Ok(Self::Minimal),
            "default" => Ok(Self::Default),
            "strict" => Ok(Self::Strict),
            _ => Err(format!(
                "unknown profile {value:?}; expected minimal, default or strict"
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Severity {
    Info,
    #[default]
    Warning,
    Error,
}

impl std::str::FromStr for Severity {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "info" => Ok(Self::Info),
            "warning" => Ok(Self::Warning),
            "error" => Ok(Self::Error),
            _ => Err(format!(
                "unknown severity {value:?}; expected info, warning or error"
            )),
        }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Config {
    scan: Scan,
    lint: Lint,
    rules: BTreeMap<String, RulePolicy>,
    frontend: Frontend,
    models: Models,
    architecture: Architecture,
    errors: Errors,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
struct Frontend {
    include_paths: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    external_include_paths: Vec<String>,
    defines: Vec<String>,
}

impl Frontend {
    fn is_empty(&self) -> bool {
        self.include_paths.is_empty()
            && self.external_include_paths.is_empty()
            && self.defines.is_empty()
    }
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
struct Models {
    functions: Vec<FunctionModel>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    domain_exceptions: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    exception_boundaries: Vec<String>,
}

impl Models {
    fn is_empty(&self) -> bool {
        self.functions.is_empty()
            && self.domain_exceptions.is_empty()
            && self.exception_boundaries.is_empty()
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct FunctionModel {
    name: String,
    parameter_types: Vec<String>,
    result_type: String,
    contract: FunctionContract,
    #[serde(skip_serializing_if = "Option::is_none")]
    success: Option<i32>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum FunctionContract {
    Status,
    Logging,
}

#[derive(Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Scan {
    exclude: Vec<String>,
    entry_paths: Vec<String>,
    cpp_standard: String,
    extensions: Vec<String>,
    max_file_bytes: u64,
    gtest_paths: Vec<String>,
}

impl Default for Scan {
    fn default() -> Self {
        Self {
            exclude: Vec::new(),
            entry_paths: Vec::new(),
            cpp_standard: "unknown".into(),
            extensions: [
                "c", "cc", "cpp", "cxx", "h", "hh", "hpp", "hxx", "ipp", "inl", "tpp",
            ]
            .map(String::from)
            .into(),
            max_file_bytes: 4_000_000,
            gtest_paths: Vec::new(),
        }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Lint {
    profile: Profile,
    fail_on: Severity,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct RulePolicy {
    enabled: Option<bool>,
    blocking: Option<bool>,
}

#[derive(Debug, Default)]
pub struct Overrides {
    pub profile: Option<Profile>,
    pub fail_on: Option<Severity>,
    pub only: Vec<String>,
    pub max_file_bytes: Option<u64>,
    pub external_include_paths: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ActiveConfig {
    profile: Profile,
    pub(crate) fail_on: Severity,
    pub(crate) max_file_bytes: u64,
    pub(crate) extensions: Vec<String>,
    cpp_standard: String,
    exclude: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    entry_paths: Vec<String>,
    gtest_paths: Vec<String>,
    pub(crate) rules: BTreeMap<&'static str, ActiveRule>,
    #[serde(skip_serializing_if = "Frontend::is_empty")]
    frontend: Frontend,
    #[serde(skip_serializing_if = "Models::is_empty")]
    models: Models,
    #[serde(skip_serializing_if = "Architecture::is_empty")]
    pub(crate) architecture: Architecture,
    #[serde(skip_serializing_if = "Errors::is_empty")]
    pub(crate) errors: Errors,
}

#[derive(Debug, Clone, Serialize)]
pub struct ActiveRule {
    pub blocking: bool,
}

impl ActiveConfig {
    pub fn rule_ids(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.rules.keys().copied()
    }

    pub fn external_include_paths(&self) -> &[String] {
        &self.frontend.external_include_paths
    }
}

#[derive(Debug)]
pub struct Settings {
    pub(crate) active: ActiveConfig,
    pub(crate) exclusions: Exclusions,
    pub(crate) entry_paths: Option<Exclusions>,
    pub(crate) gtest_paths: Exclusions,
    pub(crate) context: Context,
    pub(crate) external_include_paths: Vec<PathBuf>,
    pub(crate) registry: Registry,
    pub(crate) components: ArchitecturePaths,
    pub(crate) families: Vec<FamilyPaths>,
}

impl Settings {
    pub fn new(toml: &str, ignore: &str, overrides: Overrides) -> Result<Self, String> {
        let config: Config =
            toml::from_str(toml).map_err(|error| format!(".slopjeger.toml: {error}"))?;
        for id in config.rules.keys().chain(&overrides.only) {
            if rules::get(id).is_none() {
                return Err(format!("unknown rule {id:?}"));
            }
        }
        let profile = overrides.profile.unwrap_or(config.lint.profile);
        let mut enabled = BTreeMap::new();
        for rule in rules::catalog() {
            let policy = config.rules.get(rule.id);
            let selected = if overrides.only.is_empty() {
                policy.and_then(|policy| policy.enabled).unwrap_or(
                    rule.syntax.is_some() && (profile != Profile::Minimal || rule.minimal),
                )
            } else {
                overrides.only.iter().any(|id| id == rule.id)
            };
            if selected {
                enabled.insert(
                    rule.id,
                    ActiveRule {
                        blocking: rule.gate_eligible
                            && policy.and_then(|policy| policy.blocking).unwrap_or(false),
                    },
                );
            }
        }

        let max_file_bytes = overrides
            .max_file_bytes
            .unwrap_or(config.scan.max_file_bytes);
        if max_file_bytes == 0 || max_file_bytes > MAX_FILE_BYTES {
            return Err(format!("max_file_bytes must be in 1..={MAX_FILE_BYTES}"));
        }
        if !matches!(
            config.scan.cpp_standard.as_str(),
            "unknown" | "c++11" | "c++14" | "c++17" | "c++20" | "c++23" | "c++26"
        ) {
            return Err("scan.cpp_standard must be unknown or a supported C++ standard".into());
        }
        let mut extensions = config.scan.extensions;
        if extensions.is_empty()
            || extensions.iter().any(|extension| {
                extension.is_empty() || !extension.bytes().all(|byte| byte.is_ascii_alphanumeric())
            })
        {
            return Err(
                "scan.extensions must list alphanumeric file extensions without dots".into(),
            );
        }
        extensions
            .iter_mut()
            .for_each(|extension| extension.make_ascii_lowercase());
        extensions.sort_unstable();
        extensions.dedup();

        let mut exclude = config.scan.exclude;
        exclude.extend(
            ignore
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty() && !line.starts_with('#'))
                .map(str::to_owned),
        );
        exclude.sort_unstable();
        exclude.dedup();
        let exclusions = Exclusions::new(&exclude)?;
        let mut entry_paths = config.scan.entry_paths;
        entry_paths.sort_unstable();
        entry_paths.dedup();
        let entry_matcher = if entry_paths.is_empty() {
            None
        } else {
            Some(Exclusions::with_descendant_prefixes(&entry_paths)?)
        };
        let mut gtest_paths = config.scan.gtest_paths;
        gtest_paths.sort_unstable();
        gtest_paths.dedup();
        let gtest_matcher = Exclusions::new(&gtest_paths)?;
        let mut frontend = config.frontend;
        frontend.defines.sort_unstable();
        frontend
            .external_include_paths
            .extend(overrides.external_include_paths);
        let external_include_paths = frontend
            .external_include_paths
            .iter()
            .map(PathBuf::from)
            .collect::<Vec<_>>();
        if external_include_paths.iter().any(|path| {
            !path.is_absolute()
                || path
                    .components()
                    .any(|part| part == std::path::Component::ParentDir)
        }) {
            return Err(
                "frontend.external_include_paths requires absolute directory paths without '..'"
                    .into(),
            );
        }
        let mut paths = frontend
            .include_paths
            .iter()
            .map(PathBuf::from)
            .collect::<Vec<_>>();
        if !external_include_paths.is_empty()
            && paths
                .iter()
                .any(|path| crate::source::is_external_header_path(path))
        {
            return Err("@external: is reserved when external include paths are configured".into());
        }
        paths.extend((0..external_include_paths.len()).map(crate::source::external_header_root));
        let context = Context::new(&paths, &frontend.defines)
            .map_err(|error| format!("frontend configuration: {error}"))?;
        let models = &config.models;
        let entries = models
            .functions
            .iter()
            .map(|model| {
                let contract = match (&model.contract, model.success) {
                    (FunctionContract::Status, Some(success)) => Contract::Status { success },
                    (FunctionContract::Logging, None) => Contract::Logging,
                    _ => {
                        return Err(format!(
                        "models.functions entry {:?} requires success only for a status contract",
                        model.name
                    ))
                    }
                };
                Ok((
                    Signature {
                        name: model.name.clone(),
                        parameters: model.parameter_types.clone(),
                        result: model.result_type.clone(),
                    },
                    contract,
                ))
            })
            .collect::<Result<Vec<_>, String>>()?;
        let registry = Registry::new(entries)
            .map_err(|error| format!("invalid models.functions entry: {error:?}"))?
            .with_exceptions(&models.domain_exceptions, &models.exception_boundaries)?;
        let components = config.architecture.compile()?;
        let families = config.errors.compile()?;
        Ok(Self {
            active: ActiveConfig {
                profile,
                fail_on: overrides.fail_on.unwrap_or(config.lint.fail_on),
                max_file_bytes,
                extensions,
                cpp_standard: config.scan.cpp_standard,
                exclude,
                entry_paths,
                gtest_paths,
                rules: enabled,
                frontend,
                models: config.models,
                architecture: config.architecture,
                errors: config.errors,
            },
            exclusions,
            entry_paths: entry_matcher,
            gtest_paths: gtest_matcher,
            context,
            external_include_paths,
            registry,
            components,
            families,
        })
    }
}

pub(crate) fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
