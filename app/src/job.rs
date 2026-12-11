//! The window's way of signing in, in front of the shared fetch.
//!
//! Everything after the sign-in lives in `hcpd-job`, which the terminal version
//! uses as well.

use hcpd_core::Region;
pub use hcpd_job::{Failure, Fetched, Progress, Report, plural, save};
use hcpd_job::{detail, step};
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Command, Stdio};

/// Signs in and collects every appliance on the account. Writes nothing.
pub fn fetch(region: Region, report: &Report<'_>) -> Result<Vec<Fetched>, Failure> {
    step(report, "Sign in");
    let pkce = hcpd_core::Pkce::new();
    let code = login(region, &pkce, report)?;
    hcpd_job::fetch(region, &code, &pkce.verifier, report)
}

/// Runs the login helper and waits for the code it prints.
///
/// The helper is a separate process because the webview and this window each
/// want an event loop of their own, and they cannot both have one. Its trace
/// arrives on stderr as it happens; the answer is one line of JSON on stdout.
fn login(region: Region, pkce: &hcpd_core::Pkce, report: &Report<'_>) -> Result<String, String> {
    let helper = helper_path();
    detail(report, "Opening the Home Connect login window.");

    let mut child = Command::new(&helper)
        .arg(hcpd_core::authorize_url(region, pkce))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| {
            format!("Could not start the login window ({}): {error}", helper.display())
        })?;

    // stderr to its end first, stdout afterwards. That order is only safe
    // because the helper writes stdout exactly once, as it exits: a helper that
    // wrote more than a pipe buffer holds before closing stderr would block on
    // stdout while this loop waited on stderr, and neither would move again.
    let stderr = BufReader::new(child.stderr.take().expect("stderr was piped"));
    for line in stderr.lines().map_while(Result::ok) {
        // The trace is for us, not for the user; only the milestone earns a
        // line in the step.
        if line.contains("redirect caught") {
            detail(report, "Signed in.");
        }
        eprintln!("hcpd-login: {line}");
    }

    let output = child.wait_with_output().map_err(|error| error.to_string())?;

    // Nothing at all means the window went away without answering: quit from
    // its own menu, killed, or crashed. That is a cancelled sign-in, and saying
    // so is better than repeating a parser's complaint about an empty input,
    // which is what the user saw before.
    if output.stdout.iter().all(u8::is_ascii_whitespace) {
        return Err("Sign-in cancelled.".to_owned());
    }

    let reply: serde_json::Value = serde_json::from_slice(&output.stdout)
        .map_err(|error| format!("The login window answered with nothing usable: {error}"))?;
    if let Some(error) = reply["error"].as_str() {
        return Err(error.to_owned());
    }
    reply["code"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| "The login window returned no code.".to_owned())
}

/// Next to our own binary, which is where cargo and every bundler put it.
fn helper_path() -> PathBuf {
    let name = if cfg!(windows) { "hcpd-login.exe" } else { "hcpd-login" };
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join(name)))
        .unwrap_or_else(|| name.into())
}
