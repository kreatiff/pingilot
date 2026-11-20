//! 1Password (M6): find and run `op`, match logins to the page's real URL,
//! fill through `ExecuteScript`. Secrets live only in `Zeroizing<String>` and
//! never cross the bridge, reach the UI webview, or appear in logs.
//! SPEC "Password manager: 1Password".
//!
//! This file is the process side: discovery, a runner with a timeout, and the `op`-backed
//! [`CredentialProvider`]. What gets parsed and matched is in `pingilot_core::credentials`.
//! Logs carry the call name and the failure class only, never `op` output or item names.

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use pingilot_core::credentials::{
    self, Account, CredentialProvider, Credentials, Login, OpFailure,
};
use serde::Serialize;
use tauri::{AppHandle, Manager as _, State};
use zeroize::Zeroizing;

use crate::state::AppState;

/// The first call may wait for the user to approve with Windows Hello.
pub const APPROVAL_TIMEOUT: Duration = Duration::from_secs(60);
/// Calls that never prompt (`--version`, `account list`).
const QUICK_TIMEOUT: Duration = Duration::from_secs(20);

// ---------------------------------------------------------------------------
// Discovery
// ---------------------------------------------------------------------------

/// Where `op.exe` is: the path the user picked, then every `PATH` entry, then the WinGet links
/// folder (where `winget install` puts it, not always on the `PATH` of a running app).
pub fn discover(
    configured: Option<&Path>,
    path_var: &str,
    local_app_data: Option<&Path>,
    exists: impl Fn(&Path) -> bool,
) -> Option<PathBuf> {
    if let Some(path) = configured
        && credentials::op_path_acceptable(&path.to_string_lossy())
        && exists(path)
    {
        return Some(path.to_path_buf());
    }
    let on_path = std::env::split_paths(path_var).map(|dir| dir.join("op.exe"));
    let winget = local_app_data.map(|dir| {
        dir.join("Microsoft")
            .join("WinGet")
            .join("Links")
            .join("op.exe")
    });
    on_path.chain(winget).find(|candidate| exists(candidate))
}

pub(crate) fn discover_here(configured: Option<&Path>) -> Option<PathBuf> {
    let path_var = std::env::var("PATH").unwrap_or_default();
    let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    discover(configured, &path_var, local.as_deref(), |p| p.is_file())
}

// ---------------------------------------------------------------------------
// Running a process
// ---------------------------------------------------------------------------

/// What a finished process left behind. Output may hold secrets: it is wiped on drop.
pub struct RunOutput {
    pub exit_code: Option<i32>,
    pub stdout: Zeroizing<String>,
    /// Only ever classified ([`credentials::classify_failure`]), never logged or shown.
    pub stderr: String,
}

pub trait Runner {
    /// Run `program` with `args` (no shell), at most `timeout`. Process-level failures come back
    /// as classes: not found, timed out, or other.
    fn run(
        &self,
        program: &Path,
        args: &[String],
        timeout: Duration,
    ) -> Result<RunOutput, OpFailure>;
}

/// Runs real processes without a console window and without a shell.
pub struct SystemRunner;

impl Runner for SystemRunner {
    fn run(
        &self,
        program: &Path,
        args: &[String],
        timeout: Duration,
    ) -> Result<RunOutput, OpFailure> {
        let mut command = Command::new(program);
        command
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt as _;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = command.spawn().map_err(|err| {
            if err.kind() == std::io::ErrorKind::NotFound {
                OpFailure::NotInstalled
            } else {
                OpFailure::Other
            }
        })?;

        // Drain both pipes on their own threads so a chatty process cannot block on a full pipe.
        let drain = |pipe: Option<Box<dyn std::io::Read + Send>>| {
            std::thread::spawn(move || {
                let mut bytes = Zeroizing::new(Vec::new());
                if let Some(mut pipe) = pipe {
                    let _ = pipe.read_to_end(&mut bytes);
                }
                bytes
            })
        };
        let out = drain(
            child
                .stdout
                .take()
                .map(|p| Box::new(p) as Box<dyn std::io::Read + Send>),
        );
        let err = drain(
            child
                .stderr
                .take()
                .map(|p| Box::new(p) as Box<dyn std::io::Read + Send>),
        );

        let started = Instant::now();
        let exit_code = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status.code(),
                Ok(None) if started.elapsed() >= timeout => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(OpFailure::TimedOut);
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(25)),
                Err(_) => return Err(OpFailure::Other),
            }
        };
        let text = |bytes: Zeroizing<Vec<u8>>| String::from_utf8_lossy(&bytes).into_owned();
        let stdout = out.join().map(text).unwrap_or_default();
        let stderr = err.join().map(text).unwrap_or_default();
        Ok(RunOutput {
            exit_code,
            stdout: Zeroizing::new(stdout),
            stderr,
        })
    }
}

// ---------------------------------------------------------------------------
// The `op` provider
// ---------------------------------------------------------------------------

pub struct OpCli<R: Runner> {
    runner: R,
    program: PathBuf,
    account: Option<String>,
}

impl<R: Runner> OpCli<R> {
    pub fn new(runner: R, program: PathBuf, account: Option<String>) -> Self {
        Self {
            runner,
            program,
            account,
        }
    }

    /// One `op` call: its stdout on success, the failure class otherwise. Only the call name and
    /// the outcome are logged.
    fn call(
        &self,
        name: &'static str,
        args: &[String],
        timeout: Duration,
    ) -> Result<Zeroizing<String>, OpFailure> {
        let started = Instant::now();
        let result = self
            .runner
            .run(&self.program, args, timeout)
            .and_then(|output| {
                if output.exit_code == Some(0) {
                    Ok(output.stdout)
                } else {
                    Err(credentials::classify_failure(&output.stderr))
                }
            });
        tracing::info!(
            call = name,
            ok = result.is_ok(),
            failure = ?result.as_ref().err(),
            ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
            "op call"
        );
        result
    }

    pub fn version(&self) -> Result<String, OpFailure> {
        self.call("version", &credentials::args_version(), QUICK_TIMEOUT)
            .map(|out| out.trim().to_string())
    }

    pub fn accounts(&self) -> Result<Vec<Account>, OpFailure> {
        let out = self.call(
            "account_list",
            &credentials::args_account_list(),
            QUICK_TIMEOUT,
        )?;
        credentials::parse_accounts(&out).map_err(|_| OpFailure::Other)
    }
}

impl<R: Runner> CredentialProvider for OpCli<R> {
    fn list_logins(&self) -> Result<Vec<Login>, OpFailure> {
        let args = credentials::args_item_list(self.account.as_deref());
        let out = self.call("item_list", &args, APPROVAL_TIMEOUT)?;
        credentials::parse_item_list(&out).map_err(|_| OpFailure::Other)
    }

    fn get_login(&self, item_id: &str) -> Result<Credentials, OpFailure> {
        let args = credentials::args_item_fields(item_id, self.account.as_deref());
        let out = self.call("item_get", &args, APPROVAL_TIMEOUT)?;
        credentials::parse_fields(&out).map_err(|err| match err {
            credentials::CredentialError::NoFields => OpFailure::ItemNotFound,
            credentials::CredentialError::Parse => OpFailure::Other,
        })
    }

    fn get_otp(&self, item_id: &str) -> Result<Zeroizing<String>, OpFailure> {
        let args = credentials::args_item_otp(item_id, self.account.as_deref());
        let out = self.call("item_otp", &args, APPROVAL_TIMEOUT)?;
        credentials::parse_otp(&out).ok_or(OpFailure::ItemNotFound)
    }
}

// ---------------------------------------------------------------------------
// Commands for Settings > Passwords
// ---------------------------------------------------------------------------

/// What Settings shows after "Find 1Password CLI".
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpDetect {
    pub found: bool,
    pub path: Option<String>,
    pub version: Option<String>,
    pub supported: bool,
    pub accounts: Vec<Account>,
    /// What to do next, when something is missing.
    pub advice: Option<String>,
}

fn detect(configured: Option<&Path>) -> OpDetect {
    let missing = |failure: OpFailure, path: Option<&Path>| OpDetect {
        found: path.is_some(),
        path: path.map(|p| p.display().to_string()),
        version: None,
        supported: false,
        accounts: Vec::new(),
        advice: Some(failure.advice().to_string()),
    };
    let Some(path) = discover_here(configured) else {
        return missing(OpFailure::NotInstalled, None);
    };
    let cli = OpCli::new(SystemRunner, path.clone(), None);
    let version = match cli.version() {
        Ok(version) => version,
        Err(failure) => return missing(failure, Some(&path)),
    };
    let supported =
        credentials::parse_op_version(&version).is_some_and(credentials::version_supported);
    if !supported {
        return OpDetect {
            found: true,
            path: Some(path.display().to_string()),
            version: Some(version),
            supported,
            accounts: Vec::new(),
            advice: Some("Pingilot needs 1Password CLI version 2. Update it with: winget upgrade AgileBits.1Password.CLI".into()),
        };
    }
    let (accounts, advice) = match cli.accounts() {
        Ok(accounts) if accounts.is_empty() => (
            accounts,
            Some(OpFailure::IntegrationOff.advice().to_string()),
        ),
        Ok(accounts) => (accounts, None),
        Err(failure) => (Vec::new(), Some(failure.advice().to_string())),
    };
    OpDetect {
        found: true,
        path: Some(path.display().to_string()),
        version: Some(version),
        supported,
        accounts,
        advice,
    }
}

/// Look for `op` (at `path` when given) and report its version and the signed-in accounts.
/// Neither call prompts for approval.
#[tauri::command]
pub async fn op_detect(path: Option<String>) -> Result<OpDetect, String> {
    let configured = path.filter(|p| !p.trim().is_empty()).map(PathBuf::from);
    // The path comes from the page: refuse anything but a local op.exe before running it.
    if let Some(path) = &configured
        && !credentials::op_path_acceptable(&path.to_string_lossy())
    {
        return Err("Choose the 1Password CLI file itself, named op.exe, on a local drive.".into());
    }
    tauri::async_runtime::spawn_blocking(move || detect(configured.as_deref()))
        .await
        .map_err(|err| err.to_string())
}

/// "Test connection": list Login items with the saved path and account. This is the call that
/// triggers the first Windows Hello approval. Returns how many logins 1Password listed.
#[tauri::command]
pub async fn op_test_connection(app: AppHandle) -> Result<usize, String> {
    let (path, account) = {
        let state: State<'_, AppState> = app.state();
        let settings = state.read_config().settings.onepassword.clone();
        (settings.op_path, settings.account_id)
    };
    tauri::async_runtime::spawn_blocking(move || {
        let program = discover_here(path.as_deref()).ok_or(OpFailure::NotInstalled)?;
        OpCli::new(SystemRunner, program, account)
            .list_logins()
            .map(|l| l.len())
    })
    .await
    .map_err(|err| err.to_string())?
    .map_err(|failure| failure.advice().to_string())
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    /// One scripted reply: `(exit code, stdout, stderr)`, or a process-level failure.
    type Reply = Result<(Option<i32>, &'static str, &'static str), OpFailure>;

    /// Answers each call in order and records the arguments it was given.
    struct Script {
        calls: RefCell<Vec<Vec<String>>>,
        replies: RefCell<Vec<Reply>>,
    }

    impl Script {
        fn new(replies: Vec<Reply>) -> Self {
            Self {
                calls: RefCell::new(Vec::new()),
                replies: RefCell::new(replies.into_iter().rev().collect()),
            }
        }
    }

    impl Runner for &Script {
        fn run(&self, _p: &Path, args: &[String], _t: Duration) -> Result<RunOutput, OpFailure> {
            self.calls.borrow_mut().push(args.to_vec());
            let reply = self
                .replies
                .borrow_mut()
                .pop()
                .expect("an unexpected extra call");
            reply.map(|(exit_code, stdout, stderr)| RunOutput {
                exit_code,
                stdout: Zeroizing::new(stdout.to_string()),
                stderr: stderr.to_string(),
            })
        }
    }

    fn cli(script: &Script) -> OpCli<&Script> {
        OpCli::new(script, PathBuf::from("op.exe"), Some("ACCT".into()))
    }

    #[test]
    fn lists_logins_and_passes_the_account() {
        let script = Script::new(vec![Ok((
            Some(0),
            r#"[{"id":"a1","title":"Slack","urls":[{"href":"https://acme.slack.com/"}]}]"#,
            "",
        ))]);
        let logins = cli(&script).list_logins().expect("list");
        assert_eq!(logins[0].id, "a1");
        let call = script.calls.borrow()[0].clone();
        assert_eq!(&call[..2], ["item", "list"]);
        assert!(call.windows(2).any(|w| w == ["--account", "ACCT"]));
    }

    #[test]
    fn gets_credentials_and_codes_in_separate_calls() {
        let script = Script::new(vec![
            Ok((
                Some(0),
                r#"[{"label":"username","value":"alice"},{"label":"password","value":"pw"}]"#,
                "",
            )),
            Ok((Some(0), "123456\n", "")),
        ]);
        let provider = cli(&script);
        let creds = provider.get_login("a1").expect("login");
        assert_eq!(creds.password.as_deref().map(String::as_str), Some("pw"));
        let otp = provider.get_otp("a1").expect("otp");
        assert_eq!(otp.as_str(), "123456");
        let calls = script.calls.borrow();
        assert!(
            calls[0].contains(&"--reveal".to_string()) && !calls[0].contains(&"--otp".to_string())
        );
        assert!(
            calls[1].contains(&"--otp".to_string()) && !calls[1].contains(&"--reveal".to_string())
        );
    }

    #[test]
    fn failures_become_classes() {
        let cases = [
            (
                Ok((Some(1), "", "[ERROR] authorization prompt dismissed")),
                OpFailure::LockedOrDenied,
            ),
            (
                Ok((Some(1), "", "[ERROR] \"x\" isn't an item")),
                OpFailure::ItemNotFound,
            ),
            (
                Ok((Some(1), "", "[ERROR] couldn't connect to desktop app")),
                OpFailure::IntegrationOff,
            ),
            (Ok((Some(1), "", "weird")), OpFailure::Other),
            (Err(OpFailure::TimedOut), OpFailure::TimedOut),
            (Err(OpFailure::NotInstalled), OpFailure::NotInstalled),
            // Exit 0 but not the JSON we expect.
            (Ok((Some(0), "not json", "")), OpFailure::Other),
        ];
        for (reply, want) in cases {
            let script = Script::new(vec![reply]);
            assert_eq!(cli(&script).list_logins().err(), Some(want));
        }
        // A fill that returns no usable fields is an item problem, not a parse problem.
        let script = Script::new(vec![Ok((Some(0), r#"[{"label":"note","value":"x"}]"#, ""))]);
        assert_eq!(
            cli(&script).get_login("a1").err(),
            Some(OpFailure::ItemNotFound)
        );
    }

    #[test]
    fn reads_version_and_accounts() {
        let script = Script::new(vec![
            Ok((Some(0), "2.30.0\n", "")),
            Ok((
                Some(0),
                r#"[{"account_uuid":"ACCT1","email":"a@b.c","url":"my.1password.com"}]"#,
                "",
            )),
        ]);
        let provider = cli(&script);
        assert_eq!(provider.version().expect("version"), "2.30.0");
        assert_eq!(provider.accounts().expect("accounts")[0].id, "ACCT1");
    }

    #[test]
    fn discovery_order_is_configured_then_path_then_winget() {
        fn have(present: &[&str]) -> impl Fn(&Path) -> bool + use<> {
            let present: Vec<PathBuf> = present.iter().map(PathBuf::from).collect();
            move |p: &Path| present.iter().any(|x| x == p)
        }
        let local = Path::new("C:\\Users\\me\\AppData\\Local");
        let winget = "C:\\Users\\me\\AppData\\Local\\Microsoft\\WinGet\\Links\\op.exe";
        let on_path = "C:\\Tools\\op.exe";

        let all = have(&["C:\\picked\\op.exe", on_path, winget]);
        assert_eq!(
            discover(
                Some(Path::new("C:\\picked\\op.exe")),
                "C:\\Tools",
                Some(local),
                &all
            ),
            Some(PathBuf::from("C:\\picked\\op.exe"))
        );
        // A picked path that no longer exists falls through to PATH.
        assert_eq!(
            discover(
                Some(Path::new("C:\\gone\\op.exe")),
                "C:\\Nope;C:\\Tools",
                Some(local),
                have(&[on_path, winget])
            ),
            Some(PathBuf::from(on_path))
        );
        assert_eq!(
            discover(None, "C:\\Nope", Some(local), have(&[winget])),
            Some(PathBuf::from(winget))
        );
        assert_eq!(discover(None, "C:\\Nope", Some(local), have(&[])), None);
        assert_eq!(discover(None, "", None, have(&[])), None);
    }

    #[cfg(windows)]
    #[test]
    fn the_real_runner_captures_output_and_enforces_the_timeout() {
        let cmd = Path::new("cmd.exe");
        let out = SystemRunner
            .run(
                cmd,
                &["/C".into(), "echo hello".into()],
                Duration::from_secs(10),
            )
            .expect("echo");
        assert_eq!(out.exit_code, Some(0));
        assert_eq!(out.stdout.trim(), "hello");

        let out = SystemRunner
            .run(
                cmd,
                &["/C".into(), "exit 3".into()],
                Duration::from_secs(10),
            )
            .expect("exit");
        assert_eq!(out.exit_code, Some(3));

        let slow = SystemRunner.run(
            Path::new("powershell.exe"),
            &[
                "-NoProfile".into(),
                "-Command".into(),
                "Start-Sleep 20".into(),
            ],
            Duration::from_millis(400),
        );
        assert_eq!(slow.err(), Some(OpFailure::TimedOut));

        let missing = SystemRunner.run(
            Path::new("definitely-not-a-program.exe"),
            &[],
            Duration::from_secs(1),
        );
        assert_eq!(missing.err(), Some(OpFailure::NotInstalled));
    }

    /// A whole session of `op` calls, with secrets, titles and error text in everything `op`
    /// said. None of it may reach the logs (CLAUDE.md: never log anything from `op`).
    #[test]
    fn logs_from_a_full_session_contain_nothing_from_op() {
        const TITLE: &str = "Sekrit-Title-91";
        const USER: &str = "sekrit.user@example.com";
        const PASSWORD: &str = "p@ss-W0rd-77";
        const OTP: &str = "48151623";
        const VAULT: &str = "Sekrit-Vault";
        const ACCOUNT_EMAIL: &str = "owner@sekrit-corp.example";

        let list = format!(
            r#"[{{"id":"a1","title":"{TITLE}","additional_information":"{USER}","urls":[{{"href":"https://acme.slack.com/"}}]}}]"#
        );
        let fields = format!(
            r#"[{{"label":"username","value":"{USER}"}},{{"label":"password","value":"{PASSWORD}"}}]"#
        );
        let accounts = format!(
            r#"[{{"account_uuid":"ACCT1","email":"{ACCOUNT_EMAIL}","url":"my.1password.com"}}]"#
        );
        let otp = format!(
            "{OTP}
"
        );
        let denied = format!("[ERROR] vault {VAULT} item {TITLE}: authorization prompt dismissed");
        let missing = format!("[ERROR] \"{TITLE}\" isn't an item in vault {VAULT}");
        let list: &'static str = Box::leak(list.into_boxed_str());
        let fields: &'static str = Box::leak(fields.into_boxed_str());
        let accounts: &'static str = Box::leak(accounts.into_boxed_str());
        let otp: &'static str = Box::leak(otp.into_boxed_str());
        let denied: &'static str = Box::leak(denied.into_boxed_str());
        let missing: &'static str = Box::leak(missing.into_boxed_str());

        let script = Script::new(vec![
            Ok((
                Some(0),
                "2.30.0
",
                "",
            )),
            Ok((Some(0), accounts, "")),
            Ok((Some(0), list, "")),
            Ok((Some(0), fields, "")),
            Ok((Some(0), otp, "")),
            Ok((Some(1), "", denied)),
            Ok((Some(1), "", missing)),
            Ok((Some(0), "not json at all", "")),
            Err(OpFailure::TimedOut),
        ]);
        let provider = cli(&script);
        let (_, logs) = crate::test_support::capture_logs(|| {
            let _ = provider.version();
            let _ = provider.accounts();
            let _ = provider.list_logins();
            let _ = provider.get_login("a1");
            let _ = provider.get_otp("a1");
            let _ = provider.list_logins(); // dismissed
            let _ = provider.get_login("gone"); // not found
            let _ = provider.list_logins(); // unparsable
            let _ = provider.get_otp("a1"); // timed out
        });

        assert!(
            logs.contains("op call"),
            "the session should log something: {logs:?}"
        );
        for secret in [
            TITLE,
            USER,
            PASSWORD,
            OTP,
            VAULT,
            ACCOUNT_EMAIL,
            "authorization prompt",
            "isn't an item",
            "a1",
            "gone",
        ] {
            assert!(
                !logs.contains(secret),
                "the log leaks {secret:?}:
{logs}"
            );
        }
    }
}
