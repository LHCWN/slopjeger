mod output;
mod sarif;

use clap::{Parser, Subcommand, ValueEnum};
use slopjeger_core::comparison::{check_baseline, compare_git, write_baseline};
use slopjeger_core::config::{
    Overrides, Profile, Settings, Severity, MAX_WORKERS, POLICY_FILE_BYTES,
};
use slopjeger_core::diagnostic::Report;
use slopjeger_core::engine::{scan, ScanOptions};
use slopjeger_core::rules;
use slopjeger_core::source::FilesystemSnapshot;
use std::ffi::{OsStr, OsString};
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;

#[derive(Parser)]
#[command(name = "slopjeger", version, about = "SlopJeger checks C++ source")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Check a source tree or selected paths.
    Check(Check),
    /// Review observed error conventions for configured operation families.
    Conventions(Conventions),
    /// List registered checks.
    Rules,
    /// Explain one registered check.
    Explain { rule: String },
}

#[derive(Clone, Copy, Default, ValueEnum)]
enum Format {
    #[default]
    Text,
    Json,
    Sarif,
}

#[derive(clap::Args)]
struct Check {
    /// Root containing the source tree and project policy.
    #[arg(long, default_value = ".")]
    root: PathBuf,
    /// Restrict findings to these paths, relative to the scan root.
    paths: Vec<PathBuf>,
    /// Select the report format.
    #[arg(long, value_enum, default_value = "text")]
    format: Format,
    /// Replace the selected rule set with these comma-separated IDs.
    #[arg(long, value_delimiter = ',')]
    only: Vec<String>,
    /// Select minimal, default or strict.
    #[arg(long)]
    profile: Option<Profile>,
    /// Set the severity threshold for gate-eligible findings.
    #[arg(long)]
    fail_on: Option<Severity>,
    /// Maximum bytes per eligible file.
    #[arg(long)]
    max_file_bytes: Option<u64>,
    /// Append an absolute directory to the external header search order.
    #[arg(long = "external-include-path")]
    external_include_paths: Vec<String>,
    /// Number of parser workers (1–32).
    #[arg(long, default_value_t = 1, value_parser = clap::value_parser!(u32).range(1..=MAX_WORKERS as i64))]
    workers: u32,
    /// Compare against this Git revision and report new findings.
    #[arg(long, conflicts_with_all = ["baseline", "write_baseline"])]
    diff: Option<OsString>,
    /// Apply a previously recorded baseline.
    #[arg(long, conflicts_with = "write_baseline")]
    baseline: Option<PathBuf>,
    /// Explicitly write the current findings to a baseline file.
    #[arg(long)]
    write_baseline: Option<PathBuf>,
}

#[derive(clap::Args)]
struct Conventions {
    /// Root containing the source tree and project policy.
    #[arg(long, default_value = ".")]
    root: PathBuf,
    /// Limit observations to these paths, relative to the scan root.
    paths: Vec<PathBuf>,
    /// Select the report format.
    #[arg(long, value_enum, default_value = "text")]
    format: Format,
    /// Append an absolute directory to the external header search order.
    #[arg(long = "external-include-path")]
    external_include_paths: Vec<String>,
    /// Number of parser workers (1–32).
    #[arg(long, default_value_t = 1, value_parser = clap::value_parser!(u32).range(1..=MAX_WORKERS as i64))]
    workers: u32,
}

fn main() -> ExitCode {
    match run() {
        Ok(code) => ExitCode::from(code),
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
        Err(error) => {
            let _ = writeln!(io::stderr().lock(), "SlopJeger: {error}");
            ExitCode::from(2)
        }
    }
}

fn run() -> io::Result<u8> {
    let args = std::env::args_os().collect::<Vec<_>>();
    let cli = match Cli::try_parse_from(&args) {
        Ok(cli) => cli,
        Err(error) if !error.use_stderr() => {
            error.print()?;
            return Ok(0);
        }
        Err(error) => {
            if let Some(format) = requested_machine_format(&args) {
                let mut report = Report::failed("invalid_request", error.to_string());
                if args.get(1).is_some_and(|command| command == "conventions") {
                    report.mode = "conventions";
                }
                return output::report(&report, format, None);
            }
            error.print()?;
            return Ok(2);
        }
    };
    match cli.command {
        Command::Check(request) => {
            let (report, root) = check(&request);
            output::report(&report, request.format, root.as_deref())
        }
        Command::Conventions(request) => {
            let (mut report, root) = check(&Check {
                root: request.root,
                paths: request.paths,
                format: request.format,
                only: vec!["errors.inconsistent-strategy".into()],
                profile: None,
                fail_on: None,
                max_file_bytes: None,
                external_include_paths: request.external_include_paths,
                workers: request.workers,
                diff: None,
                baseline: None,
                write_baseline: None,
            });
            report.mode = "conventions";
            output::report(&report, request.format, root.as_deref())
        }
        Command::Rules => {
            let mut stdout = io::stdout().lock();
            let mut catalog: Vec<_> = rules::catalog().iter().collect();
            catalog.sort_unstable_by_key(|rule| rule.id);
            for rule in catalog {
                writeln!(stdout, "{}\t{} (advisory)", rule.id, rule.title)?;
            }
            Ok(0)
        }
        Command::Explain { rule } => {
            let Some(rule) = rules::get(&rule) else {
                writeln!(io::stderr().lock(), "unknown rule {rule:?}")?;
                return Ok(2);
            };
            writeln!(
                io::stdout().lock(),
                "{} (version {}, advisory)\n\n{}\n{}\n{}",
                rule.id,
                rule.version,
                rule.description,
                rule.suggestion,
                rule.legitimate_if
            )?;
            Ok(0)
        }
    }
}

fn requested_machine_format(args: &[OsString]) -> Option<Format> {
    if !args.get(1).map(OsString::as_os_str).is_some_and(|command| {
        command == OsStr::new("check") || command == OsStr::new("conventions")
    }) {
        return None;
    }
    let mut args = args.iter().skip(2).take_while(|arg| *arg != "--");
    while let Some(arg) = args.next() {
        let format = if arg == "--format" {
            args.next().and_then(|value| value.to_str())
        } else {
            arg.to_str().and_then(|arg| arg.strip_prefix("--format="))
        };
        match format {
            Some("json") => return Some(Format::Json),
            Some("sarif") => return Some(Format::Sarif),
            _ => {}
        }
    }
    None
}

fn check(request: &Check) -> (Report, Option<PathBuf>) {
    let (mut report, root) = match prepare(request) {
        Ok((snapshot, settings)) => {
            let options = ScanOptions {
                workers: request.workers as usize,
                partial_selection: snapshot.is_partial_selection(),
            };
            let report = if let Some(revision) = &request.diff {
                compare_git(
                    &request.root,
                    revision,
                    &request.paths,
                    &settings,
                    options.workers,
                )
            } else if let Some(location) = &request.baseline {
                check_baseline(&snapshot, &settings, options, location)
            } else if let Some(location) = &request.write_baseline {
                write_baseline(&snapshot, &settings, options, location)
            } else {
                scan(&snapshot, &settings, options)
            };
            (report, Some(snapshot.root().to_path_buf()))
        }
        Err((code, message)) => (Report::failed(code, message), None),
    };
    if request.diff.is_some() {
        report.mode = "diff";
    } else if request.baseline.is_some() {
        report.mode = "baseline";
    } else if request.write_baseline.is_some() {
        report.mode = "baseline_write";
    }
    (report, root)
}

fn prepare(request: &Check) -> Result<(FilesystemSnapshot, Settings), (&'static str, String)> {
    let mut snapshot = FilesystemSnapshot::new(&request.root)
        .map_err(|error| ("invalid_root", error.to_string()))?;
    let read_policy = |name| {
        snapshot
            .read_policy(name, POLICY_FILE_BYTES)
            .map_err(|error| ("policy_read_failed", error.to_string()))
            .and_then(|bytes| {
                String::from_utf8(bytes.unwrap_or_default())
                    .map_err(|error| ("invalid_configuration", format!("{name}: {error}")))
            })
    };
    let config = read_policy(".slopjeger.toml")?;
    let ignore = read_policy(".slopjegerignore")?;
    let settings = Settings::new(
        &config,
        &ignore,
        Overrides {
            profile: request.profile,
            fail_on: request.fail_on,
            only: request.only.clone(),
            max_file_bytes: request.max_file_bytes,
            external_include_paths: request.external_include_paths.clone(),
        },
    )
    .map_err(|error| ("invalid_configuration", error))?;
    if request.diff.is_none() {
        snapshot
            .select(&request.paths)
            .map_err(|error| ("invalid_selection", error.to_string()))?;
    }
    Ok((snapshot, settings))
}
