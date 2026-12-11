//! What the program knows, and what a key does to it. No terminal in here, so
//! all of it can be tested by pressing keys at it.

use crate::signin::Attempt;
use hcpd_core::naming::home_directory;
use hcpd_core::settings::Settings;
use hcpd_core::{Region, Target};
use hcpd_job::{Failure, Fetched, Progress, plural};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Region,
    SignIn,
    Working,
    Appliances,
}

/// The part of the appliances screen the arrow keys act on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    Appliances,
    Format,
    Folder,
}

/// What a key asks for that this module cannot do itself.
#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    None,
    Quit,
    /// Put the sign-in link on the clipboard.
    CopyLink,
    /// Show the link on the plain screen, where the terminal can select it.
    ShowLink,
    /// Start the fetch, with this authorization code.
    Fetch(String),
}

pub struct Step {
    pub title: String,
    /// Each line, and whether it is a warning.
    pub lines: Vec<(bool, String)>,
}

pub struct App {
    pub screen: Screen,
    pub settings: Settings,
    pub region: usize,
    pub attempt: Option<Attempt>,
    pub input: String,
    /// The outcome of the last action: whether it went well, and the words.
    pub notice: Option<(bool, String)>,
    pub steps: Vec<Step>,
    pub failure: Option<Failure>,
    /// Where the token says the account lives, if that is not what was chosen.
    pub suggested: Option<Region>,
    pub fetched: Vec<Fetched>,
    pub chosen: Vec<bool>,
    pub cursor: usize,
    pub format: usize,
    pub folder: String,
    pub focus: Focus,
    pub written: Vec<PathBuf>,
}

impl App {
    pub fn new(settings: Settings) -> Self {
        let region = Region::ALL.iter().position(|r| *r == settings.region).unwrap_or(0);
        let folder = settings.destination_or_default().display().to_string();
        Self {
            screen: Screen::Region,
            settings,
            region,
            attempt: None,
            input: String::new(),
            notice: None,
            steps: Vec::new(),
            failure: None,
            suggested: None,
            fetched: Vec::new(),
            chosen: Vec::new(),
            cursor: 0,
            format: 0,
            folder,
            focus: Focus::Appliances,
            written: Vec::new(),
        }
    }

    pub fn region(&self) -> Region {
        Region::ALL[self.region]
    }

    fn start_sign_in(&mut self) {
        self.attempt = Some(Attempt::new(self.region()));
        self.input.clear();
        self.notice = None;
        self.steps.clear();
        self.failure = None;
        self.suggested = None;
        self.screen = Screen::SignIn;
    }

    pub fn paste(&mut self, text: &str) {
        match (self.screen, self.focus) {
            (Screen::SignIn, _) => {
                // A paste is the whole answer, so it replaces what was there.
                self.input = text.trim().to_owned();
                self.notice = None;
            }
            (Screen::Appliances, Focus::Folder) => {
                self.folder.extend(text.trim().chars().filter(|c| !c.is_control()));
            }
            _ => {}
        }
    }

    pub fn key(&mut self, key: KeyEvent) -> Action {
        let control = key.modifiers.contains(KeyModifiers::CONTROL);
        if control && key.code == KeyCode::Char('c') {
            return Action::Quit;
        }
        match self.screen {
            Screen::Region => self.key_region(key.code),
            Screen::SignIn => self.key_sign_in(key.code, control),
            Screen::Working => self.key_working(key.code),
            Screen::Appliances => self.key_appliances(key.code, control),
        }
    }

    fn key_region(&mut self, code: KeyCode) -> Action {
        match code {
            KeyCode::Up => self.region = up(self.region, Region::ALL.len()),
            KeyCode::Down => self.region = down(self.region, Region::ALL.len()),
            KeyCode::Enter => {
                self.settings.region = self.region();
                self.settings.store();
                self.start_sign_in();
            }
            KeyCode::Char('q') | KeyCode::Esc => return Action::Quit,
            _ => {}
        }
        Action::None
    }

    fn key_sign_in(&mut self, code: KeyCode, control: bool) -> Action {
        match code {
            KeyCode::Char('y') if control => return Action::CopyLink,
            KeyCode::Char('p') if control => return Action::ShowLink,
            KeyCode::Char('u') if control => self.input.clear(),
            KeyCode::Char(c) if !control => self.input.push(c),
            KeyCode::Backspace => {
                self.input.pop();
            }
            KeyCode::Esc => {
                self.notice = None;
                self.screen = Screen::Region;
            }
            KeyCode::Enter => {
                let Some(attempt) = &self.attempt else { return Action::None };
                match attempt.code(&self.input) {
                    Ok(code) => {
                        self.notice = None;
                        self.screen = Screen::Working;
                        return Action::Fetch(code);
                    }
                    Err(error) => self.notice = Some((false, error)),
                }
            }
            _ => {}
        }
        Action::None
    }

    /// Nothing to press while it runs, except to leave.
    fn key_working(&mut self, code: KeyCode) -> Action {
        match code {
            KeyCode::Char('q') => return Action::Quit,
            KeyCode::Enter if self.failure.is_some() => {
                if let Some(region) = self.suggested {
                    self.region = Region::ALL.iter().position(|r| *r == region).unwrap_or(0);
                    self.settings.region = region;
                    self.settings.store();
                }
                // The code is spent, so trying again means signing in again.
                self.start_sign_in();
            }
            KeyCode::Esc if self.failure.is_some() => self.screen = Screen::Region,
            _ => {}
        }
        Action::None
    }

    fn key_appliances(&mut self, code: KeyCode, control: bool) -> Action {
        match code {
            KeyCode::Tab => {
                self.focus = match self.focus {
                    Focus::Appliances => Focus::Format,
                    Focus::Format => Focus::Folder,
                    Focus::Folder => Focus::Appliances,
                }
            }
            KeyCode::BackTab => {
                self.focus = match self.focus {
                    Focus::Appliances => Focus::Folder,
                    Focus::Format => Focus::Appliances,
                    Focus::Folder => Focus::Format,
                }
            }
            KeyCode::Enter => self.save(),
            // The folder is a text field and takes every other key itself.
            _ if self.focus == Focus::Folder => match code {
                KeyCode::Char('u') if control => self.folder.clear(),
                KeyCode::Char(c) if !control => self.folder.push(c),
                KeyCode::Backspace => {
                    self.folder.pop();
                }
                _ => {}
            },
            KeyCode::Char('q') => return Action::Quit,
            KeyCode::Up if self.focus == Focus::Format => {
                self.format = up(self.format, Target::ALL.len());
            }
            KeyCode::Down if self.focus == Focus::Format => {
                self.format = down(self.format, Target::ALL.len());
            }
            KeyCode::Up => self.cursor = up(self.cursor, self.fetched.len()),
            KeyCode::Down => self.cursor = down(self.cursor, self.fetched.len()),
            KeyCode::Char(' ') if self.focus == Focus::Appliances => {
                if let Some(chosen) = self.chosen.get_mut(self.cursor) {
                    *chosen = !*chosen;
                }
            }
            KeyCode::Char('a') if self.focus == Focus::Appliances => {
                let all = self.chosen.iter().all(|chosen| *chosen);
                self.chosen.fill(!all);
            }
            _ => {}
        }
        Action::None
    }

    pub fn progress(&mut self, progress: Progress) {
        let (warning, line) = match progress {
            Progress::Step(title) => {
                self.steps.push(Step { title, lines: Vec::new() });
                return;
            }
            Progress::WrongRegion(region) => {
                self.suggested = Some(region);
                return;
            }
            Progress::Detail(line) => (false, line),
            Progress::Warning(line) => (true, line),
        };
        if let Some(step) = self.steps.last_mut() {
            step.lines.push((warning, line));
        }
    }

    pub fn finished(&mut self, result: Result<Vec<Fetched>, Failure>) {
        match result {
            Ok(fetched) => {
                self.chosen = vec![true; fetched.len()];
                self.fetched = fetched;
                self.cursor = 0;
                self.focus = Focus::Appliances;
                self.notice = None;
                self.written.clear();
                self.screen = Screen::Appliances;
            }
            Err(failure) => self.failure = Some(failure),
        }
    }

    fn save(&mut self) {
        self.written.clear();
        let chosen: Vec<Fetched> = self
            .fetched
            .iter()
            .zip(&self.chosen)
            .filter(|(_, chosen)| **chosen)
            .map(|(one, _)| one.clone())
            .collect();
        if chosen.is_empty() {
            self.notice = Some((false, "Choose at least one appliance, with Space.".into()));
            return;
        }
        if self.folder.trim().is_empty() {
            self.notice = Some((false, "Enter a folder to save to.".into()));
            return;
        }

        let folder = expand(self.folder.trim());
        let result = hcpd_job::save(&chosen, Target::ALL[self.format], &folder)
            .and_then(|written| restrict(&written).map(|()| written));
        self.notice = Some(match result {
            Ok(written) => {
                self.settings.destination =
                    Some(std::path::absolute(&folder).unwrap_or_else(|_| folder.clone()));
                self.settings.store();
                let notice = format!("Saved {}.", plural(written.len(), "file", "files"));
                self.written = written;
                (true, notice)
            }
            Err(error) => (false, error),
        });
    }
}

/// Makes the files readable by their owner only. They hold the keys to the
/// appliances, and a machine one reaches by terminal is often a shared one.
#[cfg(unix)]
fn restrict(written: &[PathBuf]) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    for path in written {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
            .map_err(|error| format!("Saved, but could not protect {}: {error}", path.display()))?;
    }
    Ok(())
}

#[cfg(not(unix))]
fn restrict(_: &[PathBuf]) -> Result<(), String> {
    Ok(())
}

/// `~` is the shell's, and there is no shell here to expand it.
fn expand(folder: &str) -> PathBuf {
    match (folder.strip_prefix('~'), home_directory()) {
        (Some(""), Some(home)) => home,
        (Some(rest), Some(home)) if rest.starts_with('/') => home.join(&rest[1..]),
        _ => Path::new(folder).to_owned(),
    }
}

fn up(index: usize, count: usize) -> usize {
    if index == 0 { count.saturating_sub(1) } else { index - 1 }
}

fn down(index: usize, count: usize) -> usize {
    if index + 1 >= count { 0 } else { index + 1 }
}
