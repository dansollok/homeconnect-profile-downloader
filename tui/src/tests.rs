//! The program driven by keys and drawn into memory, with no account.

use crate::app::{Action, App, Focus, Screen};
use crate::view;
use hcpd_core::profile::{Appliance, Encryption};
use hcpd_core::settings::Settings;
use hcpd_core::{Region, archive};
use hcpd_job::{Fetched, Progress};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{Terminal, backend::TestBackend};
use std::io::{Cursor, Write};
use std::path::PathBuf;
use std::sync::Arc;

const MAPPING: &str = r#"<featureMappingFile><featureDescription>
<feature refUID="0001">BSH.Common.Setting.PowerState</feature>
</featureDescription></featureMappingFile>"#;
const DESCRIPTION: &str = r#"<device><description><type>Dishwasher</type></description>
<settingList><setting uid="0001" access="readWrite"/></settingList></device>"#;

fn fetched(ha_id: &str, name: &str) -> Fetched {
    let mut buffer = Cursor::new(Vec::new());
    let mut zip = zip::ZipWriter::new(&mut buffer);
    for (suffix, text) in [("FeatureMapping", MAPPING), ("DeviceDescription", DESCRIPTION)] {
        zip.start_file(format!("{ha_id}_{suffix}.xml"), zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
    Fetched {
        appliance: Appliance {
            ha_id: ha_id.into(),
            ha_type: "Dishwasher".into(),
            brand: "Bosch".into(),
            vib: "SMV1".into(),
            mac: format!("68-A4-0E-{ha_id}"),
            name: name.into(),
            ..Appliance::default()
        },
        encryption: Encryption::Tls { key: "KEY".into() },
        archive: Arc::new(buffer.into_inner()),
    }
}

/// With appliances on screen and a folder of its own. Settings are stored by a
/// save, so the tests that save point the configuration there too.
fn loaded(folder: &str) -> App {
    let mut app = App::new(Settings::default());
    app.finished(Ok(vec![fetched("AA", "Kitchen"), fetched("BB", "Cellar")]));
    app.folder = folder.into();
    app
}

fn press(app: &mut App, code: KeyCode) -> Action {
    app.key(KeyEvent::new(code, KeyModifiers::NONE))
}

fn screen(app: &App, width: u16, height: u16) -> String {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| view::draw(frame, app)).unwrap();
    terminal.backend().to_string()
}

#[test]
fn saving_writes_only_what_was_chosen_and_keeps_it_private() {
    let root: PathBuf = std::env::temp_dir().join(format!("hcpd-tui-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    // The only test that stores settings, so nothing races it for the variable.
    unsafe { std::env::set_var("XDG_CONFIG_HOME", root.join("config")) };
    let folder = root.join("out");
    let mut app = loaded(folder.to_str().unwrap());

    // Leave out the first, then save the second in the openHAB format.
    press(&mut app, KeyCode::Char(' '));
    press(&mut app, KeyCode::Enter);
    assert!(app.notice.as_ref().unwrap().0, "{:?}", app.notice);
    assert_eq!(app.written.len(), 1);
    let entries = archive::entries(&std::fs::read(&app.written[0]).unwrap()).unwrap();
    assert!(entries.iter().any(|(name, _)| name == "BB.json"));

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&app.written[0]).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    let drawn = screen(&app, 80, 24);
    assert!(drawn.contains("Saved 1 file.") && drawn.contains("homeconnectdirect-"), "{drawn}");

    // The same material again as hcpy, which puts both in one file.
    press(&mut app, KeyCode::Char('a'));
    press(&mut app, KeyCode::Tab);
    press(&mut app, KeyCode::Up);
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.written.len(), 1);
    let text = std::fs::read_to_string(&app.written[0]).unwrap();
    assert!(text.contains("Bosch-Dishwasher-AA") && text.contains("Bosch-Dishwasher-BB"), "{text}");

    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn saving_nothing_says_so() {
    let mut app = loaded("/nowhere");
    press(&mut app, KeyCode::Char('a'));
    press(&mut app, KeyCode::Enter);
    assert!(!app.notice.as_ref().unwrap().0);
    assert!(app.written.is_empty());
}

#[test]
fn q_is_a_letter_in_the_folder_and_quits_elsewhere() {
    let mut app = loaded("/tmp/");
    assert_eq!(press(&mut app, KeyCode::Char('q')), Action::Quit);
    app.focus = Focus::Folder;
    assert_eq!(press(&mut app, KeyCode::Char('q')), Action::None);
    assert_eq!(app.folder, "/tmp/q");
}

#[test]
fn a_pasted_redirect_starts_the_fetch() {
    let mut app = App::new(Settings::default());
    app.attempt = Some(crate::signin::Attempt::new(Region::Europe));
    app.screen = Screen::SignIn;
    assert_eq!(press(&mut app, KeyCode::Enter), Action::None);
    assert!(app.notice.is_some());
    app.paste("hcauth://auth/prod?code=abc\n");
    assert_eq!(press(&mut app, KeyCode::Enter), Action::Fetch("abc".into()));
    assert_eq!(app.screen, Screen::Working);
}

#[test]
fn the_sign_in_fits_a_standard_terminal() {
    let mut app = App::new(Settings::default());
    app.attempt = Some(crate::signin::Attempt::new(Region::NorthAmerica));
    app.screen = Screen::SignIn;
    app.notice = Some((false, "A NOTICE".into()));
    let drawn = screen(&app, 80, 24);
    for part in ["https://api-rna", "4. Paste it here", "Redirect address", "A NOTICE", "Esc back"]
    {
        assert!(drawn.contains(part), "{part} is missing:\n{drawn}");
    }
}

#[test]
fn a_wrong_region_is_offered_the_right_one() {
    let mut app = App::new(Settings::default());
    app.screen = Screen::Working;
    app.progress(Progress::Step("List appliances".into()));
    app.progress(Progress::WrongRegion(Region::China));
    app.finished(Err("No appliances found for this account!".into()));
    let drawn = screen(&app, 80, 24);
    assert!(drawn.contains("No appliances found") && drawn.contains("Greater China"), "{drawn}");
}

#[test]
fn no_screen_panics_in_a_tiny_terminal() {
    let mut app = loaded("/a/rather/long/folder/name");
    app.attempt = Some(crate::signin::Attempt::new(Region::Europe));
    for place in [Screen::Region, Screen::SignIn, Screen::Working, Screen::Appliances] {
        app.screen = place;
        for (width, height) in [(1, 1), (5, 3), (20, 8)] {
            screen(&app, width, height);
        }
    }
}
