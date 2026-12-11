//! What each screen looks like. Reads the state and changes nothing.

use crate::app::{App, Focus, Screen};
use hcpd_core::{Region, Target};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, List, ListItem, ListState, Paragraph, Wrap};

// The terminal's own palette, so the result follows its theme.
const ACCENT: Color = Color::Cyan;

pub fn draw(frame: &mut Frame, app: &App) {
    let [header, body, footer] =
        Layout::vertical([Constraint::Length(2), Constraint::Min(0), Constraint::Length(1)])
            .areas(frame.area());

    let place = match app.screen {
        Screen::Region => "Region",
        Screen::SignIn => "Sign in",
        Screen::Working => "Fetching",
        Screen::Appliances => "Save",
    };
    let title = Line::from(vec![
        "Home Connect Profile Downloader".bold().fg(ACCENT),
        "  ".into(),
        place.dim(),
    ]);
    frame.render_widget(Paragraph::new(title), header);

    let keys = match app.screen {
        Screen::Region => {
            region(frame, app, body);
            "↑↓ choose   Enter sign in   q quit"
        }
        Screen::SignIn => {
            sign_in(frame, app, body);
            "^Y copy link   ^P plain link   ^U clear   Enter continue   Esc back"
        }
        Screen::Working => {
            working(frame, app, body);
            match (&app.failure, app.suggested) {
                (None, _) => "q quit",
                (Some(_), None) => "Enter sign in again   Esc change region   q quit",
                (Some(_), Some(_)) => "Enter switch region and sign in   Esc back   q quit",
            }
        }
        Screen::Appliances => {
            appliances(frame, app, body);
            match app.focus {
                Focus::Appliances => {
                    "↑↓ move   Space choose   a all   Tab next   Enter save   q quit"
                }
                Focus::Format => "↑↓ choose   Tab next   Enter save   q quit",
                Focus::Folder => "Type a folder   ^U clear   Tab next   Enter save   ^C quit",
            }
        }
    };
    frame.render_widget(Paragraph::new(keys.dim()), footer);
}

fn region(frame: &mut Frame, app: &App, area: Rect) {
    let [intro, list] = Layout::vertical([Constraint::Length(3), Constraint::Min(0)]).areas(area);
    frame.render_widget(Paragraph::new("Which Home Connect cloud is your account in?"), intro);
    let items = Region::ALL.iter().map(|region| region.cloud_label());
    choices(frame, List::new(items), app.region, true, list);
}

fn sign_in(frame: &mut Frame, app: &App, area: Rect) {
    let link = app.attempt.as_ref().map(|attempt| attempt.url.as_str()).unwrap_or_default();
    // Cut by hand rather than wrapped, and with no border beside it: selected
    // with the mouse, it is then the link and nothing else.
    let width = area.width.max(1) as usize;
    let link: Vec<Line> = link
        .as_bytes()
        .chunks(width)
        .map(|chunk| Line::from(String::from_utf8_lossy(chunk).into_owned()).fg(ACCENT))
        .collect();

    let [steps, link_area, how, input, notice] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(link.len() as u16 + 1),
        Constraint::Length(6),
        Constraint::Length(3),
        Constraint::Min(0),
    ])
    .areas(area);

    frame.render_widget(Paragraph::new("1. Open this link in a browser on any computer:"), steps);
    frame.render_widget(Paragraph::new(link), link_area);
    frame.render_widget(
        Paragraph::new(vec![
            Line::from("2. Sign in there. At the end you land on an address that contains"),
            Line::from("   /auth/prod?code=... The page itself may be blank or show an error."),
            Line::from("3. Copy the whole address from the address bar. If it is not there, it"),
            Line::from("   is in the browser's console (F12), and that message will do."),
            Line::from("4. Paste it here and press Enter."),
        ]),
        how,
    );

    // The end of it, since that is where typing happens.
    let room = input.width.saturating_sub(3) as usize;
    let flat: Vec<char> = app.input.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let shown: String = flat[flat.len().saturating_sub(room)..].iter().collect();
    let block = Block::bordered().title(" Redirect address ").border_style(ACCENT);
    let inner = block.inner(input);
    let cursor = Span::raw(&shown).width() as u16;
    frame.render_widget(Paragraph::new(shown).block(block), input);
    frame.set_cursor_position((inner.x + cursor, inner.y));
    show_notice(frame, app, notice);
}

fn working(frame: &mut Frame, app: &App, area: Rect) {
    let mut lines = Vec::new();
    for (index, step) in app.steps.iter().enumerate() {
        let open = index + 1 == app.steps.len();
        let mark = match (open, &app.failure) {
            (true, Some(_)) => "✗ ".red(),
            (true, None) => "… ".fg(ACCENT),
            (false, _) => "✓ ".green(),
        };
        lines.push(Line::from(vec![mark, step.title.clone().bold()]));
        for (warning, line) in &step.lines {
            let line = Line::from(format!("    {line}"));
            // Detail matters while its step is open; a warning always does.
            if *warning {
                lines.push(line.yellow());
            } else if open {
                lines.push(line.dim());
            }
        }
    }
    if app.steps.is_empty() {
        lines.push("Contacting Home Connect…".into());
    }
    if let Some(failure) = &app.failure {
        lines.push(Line::default());
        lines.push(Line::from(failure.message.clone()).red().bold());
        lines.extend(failure.causes.iter().map(|cause| Line::from(format!("  {cause}")).dim()));
        if let Some(region) = app.suggested {
            lines.push(format!("Enter switches to {}.", region.label()).into());
        }
    }
    // Kept at the bottom, where the news is, once it outgrows the screen.
    let paragraph = Paragraph::new(lines).wrap(Wrap { trim: false });
    let rows: usize = paragraph.line_count(area.width);
    let scroll = rows.saturating_sub(area.height as usize) as u16;
    frame.render_widget(paragraph.scroll((scroll, 0)), area);
}

fn appliances(frame: &mut Frame, app: &App, area: Rect) {
    let [list, format, folder, notice] = Layout::vertical([
        Constraint::Min(4),
        Constraint::Length(Target::ALL.len() as u16 + 2),
        Constraint::Length(3),
        Constraint::Length(3 + app.written.len().min(4) as u16),
    ])
    .areas(area);

    let items = app.fetched.iter().zip(&app.chosen).map(|(one, chosen)| {
        ListItem::new(Line::from(vec![
            if *chosen { "[x] ".green() } else { "[ ] ".into() },
            one.appliance.label().into(),
            format!("  {}, {}", one.appliance.description(), one.encryption.label()).dim(),
        ]))
    });
    let block = panel(" Appliances ", app.focus == Focus::Appliances);
    let focused = app.focus == Focus::Appliances;
    choices(frame, List::new(items).block(block), app.cursor, focused, list);

    let items = Target::ALL.iter().enumerate().map(|(index, target)| {
        let mark = if index == app.format { "(•) ".green() } else { "( ) ".into() };
        ListItem::new(Line::from(vec![mark, target.label().into()]))
    });
    let focused = app.focus == Focus::Format;
    let block = panel(" Format ", focused);
    choices(frame, List::new(items).block(block), app.format, focused, format);

    let focused = app.focus == Focus::Folder;
    let block = panel(" Folder ", focused);
    let inner = block.inner(folder);
    let room = inner.width.saturating_sub(1) as usize;
    let characters: Vec<char> = app.folder.chars().collect();
    let shown: String = characters[characters.len().saturating_sub(room)..].iter().collect();
    let cursor = Span::raw(&shown).width() as u16;
    frame.render_widget(Paragraph::new(shown).block(block), folder);
    if focused {
        frame.set_cursor_position((inner.x + cursor, inner.y));
    }
    show_notice(frame, app, notice);
}

/// The last outcome, and the files it left behind.
fn show_notice(frame: &mut Frame, app: &App, area: Rect) {
    let Some((good, text)) = &app.notice else { return };
    let mut lines =
        vec![Line::from(text.clone()).fg(if *good { Color::Green } else { Color::Red })];
    if !app.written.is_empty() {
        lines.push("These files hold your appliances' keys. Keep them private.".yellow().into());
        // The folder is on screen already, so the names are enough.
        lines.extend(app.written.iter().map(|path| {
            Line::from(path.file_name().unwrap_or_default().to_string_lossy().into_owned())
        }));
    }
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), area);
}

fn panel(title: &str, focused: bool) -> Block<'_> {
    let style = if focused { Style::new().fg(ACCENT) } else { Style::new().dim() };
    Block::bordered().title(title).border_style(style)
}

fn choices(frame: &mut Frame, list: List, selected: usize, focused: bool, area: Rect) {
    let style = if focused { Style::new().add_modifier(Modifier::REVERSED) } else { Style::new() };
    let mut state = ListState::default().with_selected(Some(selected));
    frame.render_stateful_widget(
        list.highlight_symbol(if focused { "> " } else { "  " }).highlight_style(style),
        area,
        &mut state,
    );
}
