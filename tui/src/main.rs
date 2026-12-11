//! The downloader in a terminal, for a machine with no display.
//!
//! The fetch and the files are the window's own, from `hcpd-job`. Only the
//! sign-in differs; see `signin.rs`.

mod app;
mod signin;
#[cfg(test)]
mod tests;
mod view;

use app::{Action, App};
use base64::{Engine, engine::general_purpose::STANDARD};
use hcpd_core::settings::Settings;
use hcpd_job::{Failure, Fetched, Progress};
use ratatui::DefaultTerminal;
use ratatui::crossterm::event::{
    self, DisableBracketedPaste, EnableBracketedPaste, Event, KeyEventKind,
};
use ratatui::crossterm::execute;
use std::io::{IsTerminal, Write, stdin, stdout};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

const HELP: &str = "\
Fetches Home Connect appliance profiles, in a terminal.

Usage: hcpd-tui [--help | --version]

There are no other options: region, format and folder are chosen on screen.
Signing in needs a browser, which may be on a different computer.";

enum News {
    Progress(Progress),
    Finished(Result<Vec<Fetched>, Failure>),
}

fn main() -> std::io::Result<()> {
    match std::env::args().nth(1).as_deref() {
        None => {}
        Some("-h" | "--help") => {
            println!("{HELP}");
            return Ok(());
        }
        Some("-V" | "--version") => {
            println!("hcpd-tui {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        Some(other) => {
            eprintln!("Unknown option: {other}\n\n{HELP}");
            std::process::exit(2);
        }
    }
    if !stdin().is_terminal() || !stdout().is_terminal() {
        eprintln!("hcpd-tui needs an interactive terminal.");
        std::process::exit(1);
    }

    let mut terminal = open()?;
    let result = run(&mut terminal, App::new(Settings::load()));
    close();
    result
}

/// Bracketed paste matters here: without it a pasted address arrives as single
/// keys, and a line break in it would press Enter halfway through.
fn open() -> std::io::Result<DefaultTerminal> {
    let terminal = ratatui::try_init()?;
    execute!(stdout(), EnableBracketedPaste)?;
    Ok(terminal)
}

fn close() {
    let _ = execute!(stdout(), DisableBracketedPaste);
    ratatui::restore();
}

fn run(terminal: &mut DefaultTerminal, mut app: App) -> std::io::Result<()> {
    let mut news: Option<Receiver<News>> = None;
    loop {
        while let Some(item) = news.as_ref().and_then(|news| news.try_recv().ok()) {
            match item {
                News::Progress(progress) => app.progress(progress),
                News::Finished(result) => app.finished(result),
            }
        }
        terminal.draw(|frame| view::draw(frame, &app))?;

        if !event::poll(Duration::from_millis(100))? {
            continue;
        }
        let action = match event::read()? {
            // Windows reports the release as well.
            Event::Key(key) if key.kind != KeyEventKind::Release => app.key(key),
            Event::Paste(text) => {
                app.paste(&text);
                Action::None
            }
            _ => Action::None,
        };
        let link = app.attempt.as_ref().map(|attempt| attempt.url.clone()).unwrap_or_default();
        match action {
            Action::None => {}
            // A fetch still running writes nothing, so it can simply end here.
            Action::Quit => return Ok(()),
            Action::CopyLink => {
                copy(&link)?;
                app.notice = Some((
                    true,
                    "Sent to the clipboard. Not every terminal allows that; if nothing \
                     pastes, use ^P."
                        .into(),
                ));
            }
            Action::ShowLink => {
                close();
                println!("\n{link}\n\nPress Enter to go back.");
                stdin().read_line(&mut String::new())?;
                *terminal = open()?;
            }
            Action::Fetch(code) => {
                if let Some(attempt) = &app.attempt {
                    news = Some(fetch(app.region(), code, attempt.verifier.clone()));
                }
            }
        }
    }
}

/// Asks the terminal to set the clipboard (OSC 52). The request travels with the
/// output, so over ssh it reaches the computer the user is sitting at.
fn copy(text: &str) -> std::io::Result<()> {
    let mut out = stdout();
    write!(out, "\x1b]52;c;{}\x07", STANDARD.encode(text))?;
    out.flush()
}

fn fetch(region: hcpd_core::Region, code: String, verifier: String) -> Receiver<News> {
    let (sender, receiver) = channel();
    std::thread::spawn(move || {
        let progress = sender.clone();
        let report = move |item| {
            let _ = progress.send(News::Progress(item));
        };
        let result = hcpd_job::fetch(region, &code, &verifier, &report);
        let _ = sender.send(News::Finished(result));
    });
    receiver
}
