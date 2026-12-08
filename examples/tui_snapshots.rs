//! Render every view of the terminal console, from the live database, to standalone
//! colour HTML files (used for the README screenshots):
//!
//! ```sh
//! cargo run --release --example tui_snapshots -- docs/tui
//! ```

use memorymesh::db;
use memorymesh::tui::{App, TABS};
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::style::{Color, Modifier};

const BG: &str = "#0d1117";
const FG: &str = "#d7dde6";

fn css(c: Color, default: &str) -> String {
    match c {
        Color::Rgb(r, g, b) => format!("#{r:02x}{g:02x}{b:02x}"),
        Color::Black => "#0d1117".into(),
        Color::White => "#ffffff".into(),
        Color::Gray => "#a0a8b4".into(),
        Color::DarkGray => "#5c6370".into(),
        _ => default.into(),
    }
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn html(buf: &Buffer, title: &str) -> String {
    let w = buf.area.width as usize;
    let mut body = String::new();
    for row in buf.content.chunks(w) {
        let mut cur = String::new();
        let mut run = String::new();
        for cell in row {
            let mut fg = css(cell.fg, FG);
            let mut bg = css(cell.bg, BG);
            if cell.modifier.contains(Modifier::REVERSED) {
                std::mem::swap(&mut fg, &mut bg);
            }
            let mut st = format!("color:{fg};background:{bg}");
            if cell.modifier.contains(Modifier::BOLD) {
                st += ";font-weight:700";
            }
            if cell.modifier.contains(Modifier::UNDERLINED) {
                st += ";text-decoration:underline";
            }
            if st != cur {
                if !run.is_empty() {
                    body += &format!("<span style=\"{cur}\">{}</span>", esc(&run));
                    run.clear();
                }
                cur = st;
            }
            run += cell.symbol();
        }
        body += &format!("<span style=\"{cur}\">{}</span>\n", esc(&run));
    }
    format!(
        "<!doctype html><meta charset=utf-8><title>{title}</title>\
         <style>body{{margin:0;background:{BG}}}pre{{margin:0;padding:18px 20px;font:15px/1.28 'JetBrains Mono','SF Mono',Menlo,monospace;color:{FG};background:{BG}}}</style>\
         <pre>{body}</pre>"
    )
}

fn text(buf: &Buffer) -> String {
    buf.content
        .chunks(buf.area.width as usize)
        .map(|r| {
            r.iter()
                .map(|c| c.symbol())
                .collect::<String>()
                .trim_end()
                .to_string()
        })
        .collect::<Vec<_>>()
        .join("\n")
        + "\n"
}

fn save(out: &std::path::Path, name: &str, title: &str, buf: &Buffer) -> std::io::Result<()> {
    std::fs::write(out.join(format!("tui-{name}.html")), html(buf, title))?;
    std::fs::write(out.join(format!("tui-{name}.txt")), text(buf))
}

fn key(a: &mut App, c: KeyCode) {
    a.on_key(KeyEvent::from(c));
}

fn typ(a: &mut App, s: &str) {
    for ch in s.chars() {
        key(a, KeyCode::Char(ch));
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let out = std::path::PathBuf::from(
        std::env::args()
            .nth(1)
            .unwrap_or_else(|| "tui-shots".into()),
    );
    std::fs::create_dir_all(&out)?;
    let mut app = App::new(db::open()?, "tui")?;
    let (w, h) = (168, 46);
    for (i, tab) in TABS.iter().enumerate() {
        key(&mut app, KeyCode::Esc);
        key(&mut app, KeyCode::Char((b'1' + i as u8) as char));
        let name = tab.title().to_lowercase();
        match name.as_str() {
            "ask" => {
                typ(&mut app, "server_a");
                key(&mut app, KeyCode::Tab);
                typ(&mut app, "python_version");
                key(&mut app, KeyCode::Tab);
                typ(&mut app, "prod");
                key(&mut app, KeyCode::Enter);
            }
            "teach" => {
                typ(&mut app, "server_a");
                key(&mut app, KeyCode::Tab);
                typ(&mut app, "python_version");
                key(&mut app, KeyCode::Tab);
                typ(&mut app, "3.13");
                key(&mut app, KeyCode::Tab);
                typ(&mut app, "prod");
                key(&mut app, KeyCode::Tab);
                key(&mut app, KeyCode::Tab);
                typ(&mut app, "ops-team");
            }
            "privacy" => {
                key(&mut app, KeyCode::Char('s'));
                typ(
                    &mut app,
                    "Reach Ravi at ravi.kumar@gmail.com or 9876543210, pan: ABCDE1234F",
                );
                key(&mut app, KeyCode::Enter);
            }
            "graph" => key(&mut app, KeyCode::Char('a')),
            _ => {}
        }
        save(&out, &name, tab.title(), &app.render_buffer(w, h))?;
        if name == "conflicts" {
            key(&mut app, KeyCode::Enter);
            save(&out, "inspector", "Inspector", &app.render_buffer(w, h))?;
            key(&mut app, KeyCode::Esc);
        }
    }
    key(&mut app, KeyCode::Esc);
    key(&mut app, KeyCode::Char('?'));
    save(&out, "help", "Keys", &app.render_buffer(w, h))?;
    println!("wrote {} views to {}", TABS.len() + 2, out.display());
    Ok(())
}
