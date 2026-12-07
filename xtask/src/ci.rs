//! `cargo xtask ci [core|app|all]`: the CI checks, runnable locally.
//!
//! `.github/workflows/ci.yml` calls `cargo xtask ci core` (Linux job) and
//! `cargo xtask ci app` (Windows job), so a local run executes exactly what CI
//! does. Add or change a check here, not in the workflow.
//!
//! `cargo deny` and zizmor are not run here: they need tools that are not part
//! of the dev setup, and CI runs them in their own jobs.

use std::process::{Command, ExitCode};
use std::time::Instant;

/// Which CI job to reproduce.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Job {
    /// The Linux job: formatting, clippy and tests for the pure crates.
    Core,
    /// The Windows job: UI checks and build, workspace clippy and tests, licence file.
    App,
    /// Everything that applies to this OS, without running anything twice.
    All,
}

impl Job {
    pub fn parse(arg: Option<&str>) -> Result<Self, String> {
        match arg {
            None | Some("all") => Ok(Self::All),
            Some("core") => Ok(Self::Core),
            Some("app") => Ok(Self::App),
            Some(other) => Err(format!(
                "unknown ci job: {other} (expected core, app or all)"
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Cargo,
    Pnpm,
    /// `cargo xtask licenses --check`, run in-process.
    LicensesCheck,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Step {
    pub name: &'static str,
    pub tool: Tool,
    pub args: &'static [&'static str],
    /// Needs the Tauri app to build, which only works on Windows.
    pub windows_only: bool,
}

const FMT: Step = Step {
    name: "rustfmt",
    tool: Tool::Cargo,
    args: &["fmt", "--all", "--check"],
    windows_only: false,
};
const CLIPPY_CORE: Step = Step {
    name: "clippy (pure crates)",
    tool: Tool::Cargo,
    args: &[
        "clippy",
        "-p",
        "pingilot-core",
        "-p",
        "pingilot-win",
        "-p",
        "xtask",
        "--all-targets",
        "--",
        "-D",
        "warnings",
    ],
    windows_only: false,
};
const TEST_CORE: Step = Step {
    name: "tests (pure crates)",
    tool: Tool::Cargo,
    args: &[
        "test",
        "-p",
        "pingilot-core",
        "-p",
        "pingilot-win",
        "-p",
        "xtask",
    ],
    windows_only: false,
};
const PNPM_INSTALL: Step = Step {
    name: "pnpm install",
    tool: Tool::Pnpm,
    args: &["install", "--frozen-lockfile"],
    windows_only: false,
};
const UI_CHECK: Step = Step {
    name: "svelte-check",
    tool: Tool::Pnpm,
    args: &["--dir", "ui", "check"],
    windows_only: false,
};
const UI_TEST: Step = Step {
    name: "UI tests",
    tool: Tool::Pnpm,
    args: &["--dir", "ui", "test"],
    windows_only: false,
};
const UI_BUILD: Step = Step {
    name: "UI build",
    tool: Tool::Pnpm,
    args: &["--dir", "ui", "build"],
    windows_only: false,
};
const CLIPPY_WORKSPACE: Step = Step {
    name: "clippy (workspace)",
    tool: Tool::Cargo,
    args: &[
        "clippy",
        "--workspace",
        "--all-targets",
        "--",
        "-D",
        "warnings",
    ],
    windows_only: true,
};
const TEST_WORKSPACE: Step = Step {
    name: "tests (workspace)",
    tool: Tool::Cargo,
    args: &["test", "--workspace"],
    windows_only: true,
};
const LICENSES: Step = Step {
    name: "licence file is current",
    tool: Tool::LicensesCheck,
    args: &[],
    windows_only: false,
};

const CORE_STEPS: &[Step] = &[FMT, CLIPPY_CORE, TEST_CORE];
/// Order matters: the UI must be built before the app crate compiles.
const APP_STEPS: &[Step] = &[
    PNPM_INSTALL,
    UI_CHECK,
    UI_TEST,
    UI_BUILD,
    CLIPPY_WORKSPACE,
    TEST_WORKSPACE,
    LICENSES,
];

/// The steps `job` runs on this OS. Windows-only steps are kept in the list
/// (and reported as skipped) so a Linux run says what it did not cover.
pub fn plan(job: Job, windows: bool) -> Vec<Step> {
    match job {
        Job::Core => CORE_STEPS.to_vec(),
        Job::App => APP_STEPS.to_vec(),
        // On Windows the workspace clippy and tests cover the pure crates too.
        Job::All if windows => std::iter::once(FMT)
            .chain(APP_STEPS.iter().copied())
            .collect(),
        Job::All => CORE_STEPS.iter().chain(APP_STEPS).copied().collect(),
    }
}

pub fn run(arg: Option<&str>) -> ExitCode {
    let job = match Job::parse(arg) {
        Ok(job) => job,
        Err(err) => {
            eprintln!("{err}");
            return ExitCode::FAILURE;
        }
    };
    let windows = cfg!(windows);
    let in_actions = std::env::var_os("GITHUB_ACTIONS").is_some();
    let started = Instant::now();
    let mut skipped = Vec::new();

    for step in plan(job, windows) {
        if step.windows_only && !windows {
            skipped.push(step.name);
            continue;
        }
        if in_actions {
            println!("::group::{}", step.name);
        } else {
            println!("\n==> {}", step.name);
        }
        let step_started = Instant::now();
        let result = run_step(&step);
        if in_actions {
            println!("::endgroup::");
        }
        if let Err(err) = result {
            eprintln!("\nci failed at \"{}\": {err}", step.name);
            return ExitCode::FAILURE;
        }
        println!(
            "--> {} passed ({:.0}s)",
            step.name,
            step_started.elapsed().as_secs_f64()
        );
    }

    println!("\nci passed in {:.0}s", started.elapsed().as_secs_f64());
    if !skipped.is_empty() {
        println!(
            "Skipped (Windows only, CI runs them): {}",
            skipped.join(", ")
        );
    }
    ExitCode::SUCCESS
}

fn run_step(step: &Step) -> Result<(), String> {
    let mut command = match step.tool {
        Tool::LicensesCheck => {
            return crate::write_or_check_licenses(true).map(|msg| println!("{msg}"));
        }
        Tool::Cargo => Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into())),
        Tool::Pnpm => crate::pnpm_command(),
    };
    let root = crate::repo_root()?;
    let status = command
        .args(step.args)
        .current_dir(root)
        .status()
        .map_err(|err| format!("could not start {:?}: {err}", step.tool))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("exited with {status}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(steps: &[Step]) -> Vec<&'static str> {
        steps.iter().map(|s| s.name).collect()
    }

    #[test]
    fn parses_job_names() {
        assert_eq!(Job::parse(None), Ok(Job::All));
        assert_eq!(Job::parse(Some("core")), Ok(Job::Core));
        assert_eq!(Job::parse(Some("app")), Ok(Job::App));
        assert!(Job::parse(Some("windows")).is_err());
    }

    #[test]
    fn all_on_windows_runs_each_check_once() {
        let steps = plan(Job::All, true);
        assert_eq!(steps.first(), Some(&FMT));
        assert!(!steps.contains(&CLIPPY_CORE));
        assert!(!steps.contains(&TEST_CORE));
        assert!(steps.contains(&CLIPPY_WORKSPACE));
        let mut unique = names(&steps);
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), steps.len());
    }

    #[test]
    fn all_elsewhere_keeps_pure_crate_checks() {
        let steps = plan(Job::All, false);
        assert!(steps.contains(&CLIPPY_CORE));
        assert!(steps.contains(&TEST_CORE));
        assert!(steps.contains(&UI_TEST));
        assert!(steps.contains(&LICENSES));
    }

    #[test]
    fn ui_is_built_before_the_app_compiles() {
        let steps = plan(Job::App, true);
        let pos = |s: Step| steps.iter().position(|x| *x == s);
        assert!(pos(PNPM_INSTALL) < pos(UI_BUILD));
        assert!(pos(UI_BUILD) < pos(CLIPPY_WORKSPACE));
    }

    /// The workflow must delegate to this command, or the two drift apart.
    #[test]
    fn ci_workflow_calls_xtask_ci() {
        let root = crate::repo_root().expect("repo root");
        let workflow =
            std::fs::read_to_string(root.join(".github/workflows/ci.yml")).expect("ci.yml");
        assert!(workflow.contains("run: cargo xtask ci core"));
        assert!(workflow.contains("run: cargo xtask ci app"));
    }
}
