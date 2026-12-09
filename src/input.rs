//! Keyboard and mouse event handling.

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use anyhow::Result;
use crossterm::event::{self, Event, KeyCode, KeyModifiers, MouseButton, MouseEventKind};
use serialport::SerialPort;

use crate::{
    commands,
    constants::{COMMAND_PREFIX, READ_TIMEOUT_MS},
    serial::send_command,
    types::App,
};

/// Poll for and handle one event. Returns true if the app should exit.
pub fn handle(app: &mut App, write_port: &Option<Arc<Mutex<Box<dyn SerialPort>>>>) -> Result<bool> {
    if !event::poll(Duration::from_millis(READ_TIMEOUT_MS))? {
        return Ok(false);
    }

    match event::read()? {
        Event::Key(key) => handle_key(app, write_port, key),
        Event::Mouse(mouse) => {
            handle_mouse(app, mouse);
            Ok(false)
        }
        _ => Ok(false),
    }
}

fn handle_key(
    app: &mut App,
    write_port: &Option<Arc<Mutex<Box<dyn SerialPort>>>>,
    key: crossterm::event::KeyEvent,
) -> Result<bool> {
    if matches!(key.code, KeyCode::Char('c' | 'C')) && key.modifiers.contains(KeyModifiers::CONTROL)
    {
        if key.modifiers.contains(KeyModifiers::SHIFT) {
            copy_selection(app);
            return Ok(false);
        }
        return Ok(true);
    }

    match key.code {
        KeyCode::Enter => {
            let raw = app.input.trim().to_owned();
            if let Some(cmd) = app.commit_input() {
                send_command(app, &cmd, write_port);
            } else if raw.starts_with(COMMAND_PREFIX) {
                if commands::dispatch(app, &raw, write_port) {
                    return Ok(true);
                }
            }
        }

        KeyCode::Up => app.history_up(),
        KeyCode::Down => app.history_down(),

        KeyCode::Left => {
            if app.cursor_pos > 0 {
                app.cursor_pos -= 1;
            }
        }
        KeyCode::Right => {
            if app.cursor_pos < app.input.len() {
                app.cursor_pos += 1;
            }
        }
        KeyCode::Home => app.cursor_pos = 0,
        KeyCode::End => app.cursor_pos = app.input.len(),

        KeyCode::Backspace => app.delete_char_before(),
        KeyCode::Delete => app.delete_char_after(),

        KeyCode::Char('w') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            while app.cursor_pos > 0 {
                app.delete_char_before();
                if app.cursor_pos > 0 && app.input[..app.cursor_pos].ends_with(' ') {
                    break;
                }
            }
        }

        KeyCode::Char(c) => app.insert_char(c),

        KeyCode::PageUp => {
            app.auto_scroll = false;
            app.scroll_offset = (app.scroll_offset + 10).min(app.output.len().saturating_sub(1));
        }
        KeyCode::PageDown => {
            if app.scroll_offset > 10 {
                app.scroll_offset -= 10;
            } else {
                app.scroll_offset = 0;
                app.auto_scroll = true;
            }
        }

        _ => {}
    }

    Ok(false)
}

fn handle_mouse(app: &mut App, mouse: crossterm::event::MouseEvent) {
    match mouse.kind {
        MouseEventKind::Down(MouseButton::Left) => {
            if let Some(pos) = output_position(app, mouse.column, mouse.row) {
                app.selection = Some((pos, pos));
                app.selecting = true;
            }
        }
        MouseEventKind::Drag(MouseButton::Left) if app.selecting => {
            if let Some(pos) = output_position(app, mouse.column, mouse.row) {
                if let Some((start, _)) = app.selection {
                    app.selection = Some((start, pos));
                }
            }
        }
        MouseEventKind::Up(MouseButton::Left) => app.selecting = false,
        MouseEventKind::ScrollUp => {
            app.auto_scroll = false;
            app.scroll_offset = (app.scroll_offset + 3).min(app.output.len().saturating_sub(1));
        }
        MouseEventKind::ScrollDown => {
            if app.scroll_offset > 3 {
                app.scroll_offset -= 3;
            } else {
                app.scroll_offset = 0;
                app.auto_scroll = true;
            }
        }
        _ => {}
    }
}

// The output pane has a 3-row header, a 3-row input, and a one-cell border.
fn output_position(app: &App, x: u16, y: u16) -> Option<(usize, usize)> {
    let (width, height) = crossterm::terminal::size().ok()?;
    let output_top = 3usize;
    let output_height = height.saturating_sub(6) as usize;
    if x < 1
        || x >= width.saturating_sub(1)
        || (y as usize) < output_top + 1
        || y >= (output_top + output_height.saturating_sub(1)) as u16
    {
        return None;
    }
    let inner_height = output_height.saturating_sub(2);
    let visible = inner_height.min(app.output.len());
    let end = app.output.len().saturating_sub(app.scroll_offset);
    let start = end.saturating_sub(visible);
    let row = (y as usize).saturating_sub(output_top + 1);
    let line = start + row;
    if line >= end {
        return None;
    }
    Some((line, (x as usize).saturating_sub(1)))
}

fn copy_selection(app: &App) {
    let Some((a, b)) = app.selection else {
        return;
    };
    let (start, end) = if a <= b { (a, b) } else { (b, a) };
    let mut selected = String::new();
    for line_idx in start.0..=end.0 {
        let Some(line) = app.output.get(line_idx) else {
            continue;
        };
        let chars: Vec<char> = line.chars().collect();
        let from = if line_idx == start.0 {
            start.1.min(chars.len())
        } else {
            0
        };
        let to = if line_idx == end.0 {
            end.1.saturating_add(1).min(chars.len())
        } else {
            chars.len()
        };
        selected.extend(chars[from..to].iter());
        if line_idx != end.0 {
            selected.push('\n');
        }
    }
    let encoded = base64(selected.as_bytes());
    use std::io::Write;
    let mut stdout = std::io::stdout();
    let _ = write!(stdout, "\x1b]52;c;{encoded}\x07");
    let _ = stdout.flush();
}

fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = ((chunk[0] as u32) << 16)
            | ((chunk.get(1).copied().unwrap_or(0) as u32) << 8)
            | chunk.get(2).copied().unwrap_or(0) as u32;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}
