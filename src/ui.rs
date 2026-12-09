use ratatui::{
    layout::{Constraint, Direction, Layout, Margin},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Borders, List, ListItem, Paragraph},
    Frame,
};

use crate::{
    protocol::is_terminal_response,
    types::{App, ConnectionStatus, ReadState},
};

pub fn ui(frame: &mut Frame, app: &App) {
    let area = frame.size();

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(1),
            Constraint::Length(3),
        ])
        .split(area);

    render_header(frame, app, chunks[0]);
    render_output(frame, app, chunks[1]);
    render_input(frame, app, chunks[2]);
}

fn render_header(frame: &mut Frame, app: &App, area: ratatui::layout::Rect) {
    let (status_text, status_color) = match &app.status {
        ConnectionStatus::Connected => ("CONNECTED   ", Color::Green),
        ConnectionStatus::Disconnected => ("DISCONNECTED", Color::Yellow),
        ConnectionStatus::Error(e) => (e.as_str(), Color::Red),
    };

    let scroll_span = if app.auto_scroll {
        Span::styled("  AUTO-SCROLL", Style::default().fg(Color::DarkGray))
    } else {
        Span::styled(
            format!("  ↕ -{}", app.scroll_offset),
            Style::default().fg(Color::Cyan),
        )
    };

    let pending_span = if !app.pending.is_empty() {
        Span::styled(
            format!("  ⧗ {} queued", app.pending.len()),
            Style::default().fg(Color::Magenta),
        )
    } else {
        Span::raw("")
    };

    let header = Paragraph::new(Line::from(vec![
        Span::styled(
            format!(" {} @ {}baud  ", app.port_path, app.baud_rate),
            Style::default()
                .fg(Color::White)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            status_text,
            Style::default()
                .fg(status_color)
                .add_modifier(Modifier::BOLD),
        ),
        scroll_span,
        pending_span,
        Span::styled(
            "  [drag] select  [C-S-c] copy  [C-c] quit  [↑↓] history  [PgUp/PgDn] scroll",
            Style::default().fg(Color::DarkGray),
        ),
    ]))
    .block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(Color::Blue))
            .border_type(BorderType::Rounded)
            .title(Span::styled(
                " atterm ",
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            )),
    );

    frame.render_widget(header, area);
}

fn render_output(frame: &mut Frame, app: &App, area: ratatui::layout::Rect) {
    let output_height = area
        .inner(&Margin {
            horizontal: 1,
            vertical: 1,
        })
        .height as usize;

    let total = app.output.len();
    let visible = output_height.min(total);
    let end = total.saturating_sub(app.scroll_offset);
    let start = end.saturating_sub(visible);
    let visible_items: Vec<ListItem> = app
        .output
        .iter()
        .enumerate()
        .skip(start)
        .take(visible)
        .map(|(idx, line)| {
            let Some((a, b)) = app.selection else {
                return ListItem::new(Line::from(Span::styled(line.clone(), line_style(line))));
            };
            let (first, last) = if a <= b { (a, b) } else { (b, a) };
            let chars: Vec<char> = line.chars().collect();
            let selected_start = if idx >= first.0 && idx <= last.0 {
                Some(
                    if idx == first.0 { first.1 } else { 0 }..if idx == last.0 {
                        last.1.saturating_add(1)
                    } else {
                        chars.len()
                    },
                )
            } else {
                None
            };
            let mut spans = Vec::new();
            for (col, ch) in chars.iter().enumerate() {
                let mut style = line_style(line);
                if selected_start
                    .as_ref()
                    .is_some_and(|range| range.contains(&col))
                {
                    style = style.bg(Color::LightBlue).fg(Color::Black);
                }
                spans.push(Span::styled(ch.to_string(), style));
            }
            ListItem::new(Line::from(spans))
        })
        .collect();

    let list = List::new(visible_items).block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(Color::DarkGray))
            .border_type(BorderType::Rounded)
            .title(Span::styled(
                format!(" Output ({} lines) ", total),
                Style::default().fg(Color::DarkGray),
            )),
    );

    frame.render_widget(list, area);
}

fn render_input(frame: &mut Frame, app: &App, area: ratatui::layout::Rect) {
    let border_color = if matches!(
        app.read_state,
        ReadState::WaitingReply | ReadState::Delaying
    ) {
        Color::Magenta
    } else {
        Color::Green
    };

    let widget = Paragraph::new(app.input.as_str())
        .style(Style::default().fg(Color::White))
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(border_color))
                .border_type(BorderType::Rounded)
                .title(Span::styled(" Command ", Style::default().fg(Color::Cyan))),
        );

    frame.render_widget(widget, area);

    let inner = area.inner(&Margin {
        horizontal: 1,
        vertical: 1,
    });
    frame.set_cursor(inner.x + app.cursor_pos as u16, inner.y);
}

fn line_style(line: &str) -> Style {
    if line.starts_with("> ") {
        Style::default().fg(Color::Yellow)
    } else if line.starts_with("[ERR]") || line.to_ascii_uppercase().starts_with("ERROR") {
        Style::default().fg(Color::Red)
    } else if line == "OK" || line.starts_with("[OK]") || is_terminal_response(line) {
        Style::default().fg(Color::Green)
    } else {
        Style::default().fg(Color::White)
    }
}
