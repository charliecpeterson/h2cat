mod terminal;

use anyhow::Result;
use crossterm::{
    event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind},
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use ratatui::{
    backend::CrosstermBackend,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Style},
    text::{Line, Span, Text},
    widgets::{Block, Borders, Clear, Paragraph, Wrap},
    Terminal,
};
use std::io::{self, Stdout};
use std::fs;
use std::time::{Duration, Instant};
use std::time::SystemTime;
use std::time::UNIX_EPOCH;
use std::path::{Path, PathBuf};

use crate::config::AppConfig;
use crate::http::{ApiClient, ChatContext, ChatRequest, ContextFile as HttpContextFile, ToolRequest};
use crate::metrics::{self, MetricEvent};
use crate::session::{self, Message, Role, SessionState};
use terminal::TerminalPane;
use tokio::sync::mpsc;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Focus {
    Chat,
    Terminal,
    Context,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Chat,
    Agent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActionMode {
    Off,
    On,
}

struct ChatAction {
    line_idx: usize,
    run_range: (u16, u16),
    command: String,
}

struct ActionHit {
    command: String,
}

enum ChatEvent {
    Ok {
        reply: String,
        session_id: Option<String>,
        latency_ms: u128,
        tool_request: Option<ToolRequest>,
    },
    Err {
        error: String,
        latency_ms: u128,
    },
}

pub async fn run(cfg: &AppConfig) -> Result<()> {
    let mut terminal = setup_terminal()?;
    let client = ApiClient::new(cfg)?;
    let res = run_app(&mut terminal, &client, cfg).await;
    restore_terminal(&mut terminal)?;
    res
}

fn setup_terminal() -> Result<Terminal<CrosstermBackend<Stdout>>> {
    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let backend = CrosstermBackend::new(stdout);
    Ok(Terminal::new(backend)?)
}

fn restore_terminal(terminal: &mut Terminal<CrosstermBackend<Stdout>>) -> Result<()> {
    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    terminal.show_cursor()?;
    Ok(())
}

async fn run_app(
    terminal: &mut Terminal<CrosstermBackend<Stdout>>,
    client: &ApiClient,
    cfg: &AppConfig,
) -> Result<()> {
    // Clear any buffered input events to avoid immediate exits.
    for _ in 0..10 {
        if event::poll(Duration::from_millis(0))? {
            let _ = event::read()?;
        } else {
            break;
        }
    }

    let mut last_tick = Instant::now();
    let tick_rate = Duration::from_millis(250);
    let mut input = String::new();
    let mut terminal_input = String::new();
    let mut pty_terminal = TerminalPane::new()?;
    let mut state = session::load_last().unwrap_or_default();
    let mut focus = Focus::Chat;
    let mut mode = Mode::Chat;
    let mut last_command: Option<String> = None;
    let mut confirm_command: Option<String> = None;
    let mut auto_approve = cfg.auto_approve_default;
    let auto_approve_allowlist = cfg.auto_approve_allowlist.clone();
    let context_allow_prefix = cfg.context_allow_prefix.clone();
    let mut show_help = false;
    let mut chat_history: Vec<String> = Vec::new();
    let mut term_history: Vec<String> = Vec::new();
    let mut chat_history_idx: Option<usize> = None;
    let mut term_history_idx: Option<usize> = None;
    let mut show_command_palette = false;
    let mut command_palette_input = String::new();
    let mut show_session_list = false;
    let mut session_summaries: Vec<session::SessionSummary> = Vec::new();
    let mut session_selected: usize = 0;
    let mut show_session_rename = false;
    let mut session_rename_input = String::new();
    let mut show_settings = false;
    let mut show_file_picker = false;
    let mut file_picker_input = String::new();
    let mut file_picker_error: Option<String> = None;
    let mut context_files: Vec<ContextFile> = load_persisted_context(&context_allow_prefix);
    let mut context_selected: usize = 0;
    let mut show_context_preview = false;
    let mut last_health_check = Instant::now() - Duration::from_secs(10);
    let mut health_status = String::from("unknown");
    let mut health_latency_ms: Option<u128> = None;
    let mut pending_message_idx: Option<usize> = None;
    let mut pending_user_input: Option<String> = None;
    let (tx, mut rx) = mpsc::unbounded_channel::<ChatEvent>();
    let spinner_frames = ["-", "\\", "|", "/"];
    let mut spinner_idx: usize = 0;
    let mut chat_scroll: usize = 0;
    let mut term_scroll: usize = 0;
    let mut chat_user_scrolled = false;
    let mut term_user_scrolled = false;
    let mut chat_max_lines: usize = 5;
    let mut term_max_lines: usize = 5;
    let mut chat_max_scroll: usize = 0;
    let mut term_max_scroll: usize = 0;
    let mut chat_actions: Vec<ChatAction> = Vec::new();
    let mut flash_message: Option<String> = None;
    let mut flash_until: Option<Instant> = None;
    let mut chat_area = Rect::default();
    let mut action_mode = ActionMode::Off;
    let mut action_index: usize = 0;
    let mut confirm_area: Option<Rect> = None;
    let mut confirm_yes_range: Option<(u16, u16)> = None;
    let mut confirm_no_range: Option<(u16, u16)> = None;
    let mut terminal_cwd = std::env::var("PWD")
        .ok()
        .or_else(|| std::env::var("HOME").ok());
    let mut key_debug = false;
    let mut last_key = String::new();

    loop {
        terminal.draw(|frame| {
            let layout = Layout::default()
                .direction(Direction::Vertical)
                .constraints([
                    Constraint::Min(5),
                    Constraint::Length(3),
                    Constraint::Length(1),
                    Constraint::Length(1),
                    Constraint::Length(1),
                ])
                .split(frame.size());

            let body_chunks = Layout::default()
                .direction(Direction::Horizontal)
                .constraints([Constraint::Percentage(65), Constraint::Percentage(35)])
                .split(layout[0]);
            chat_area = body_chunks[0];

            chat_max_lines = body_chunks[0].height.saturating_sub(2) as usize;
            let selected_line = if action_mode == ActionMode::On && !chat_actions.is_empty() {
                Some(chat_actions[action_index.min(chat_actions.len() - 1)].line_idx)
            } else {
                None
            };
            let (chat_lines, actions) = build_chat_lines(&state.messages, selected_line);
            chat_actions = actions;
            chat_max_scroll = chat_lines.len().saturating_sub(chat_max_lines);
            chat_scroll = chat_scroll.min(chat_max_scroll);
            let chat_text = Text::from(chat_lines.clone());

            let chat_style = if focus == Focus::Chat {
                Style::default().fg(Color::Yellow)
            } else {
                Style::default()
            };
            let chat_title = match mode {
                Mode::Chat => "H2 assistant (chat)",
                Mode::Agent => "H2 assistant (agent)",
            };
            let chat_border_style = match mode {
                Mode::Chat => chat_style,
                Mode::Agent => Style::default().fg(Color::Red),
            };
            let chat = Paragraph::new(chat_text)
                .block(Block::default().borders(Borders::ALL).title(chat_title).style(chat_border_style))
                .wrap(Wrap { trim: false })
                .scroll((chat_scroll as u16, 0));
            frame.render_widget(chat, body_chunks[0]);

            let right_chunks = Layout::default()
                .direction(Direction::Vertical)
                .constraints([Constraint::Percentage(60), Constraint::Percentage(40)])
                .split(body_chunks[1]);

            let term_rows = right_chunks[0].height.saturating_sub(2);
            let term_cols = right_chunks[0].width.saturating_sub(2);
            pty_terminal.set_size(term_rows, term_cols);
            let terminal_lines = pty_terminal.all_lines();
            let terminal_text = terminal_lines.join("\n");
            term_max_lines = right_chunks[0].height.saturating_sub(2) as usize;
            term_max_scroll = terminal_lines.len().saturating_sub(term_max_lines);
            term_scroll = term_scroll.min(term_max_scroll);
            let terminal_style = if focus == Focus::Terminal {
                Style::default().fg(Color::Yellow)
            } else {
                Style::default()
            };
            let terminal = Paragraph::new(terminal_text)
                .block(Block::default().borders(Borders::ALL).title("Terminal").style(terminal_style))
                .scroll((term_scroll as u16, 0));
            frame.render_widget(terminal, right_chunks[0]);

            let context_lines = build_context_text(
                &context_files,
                context_selected,
                right_chunks[1].height as usize,
            );
            let context_text = Text::from(context_lines);
            let context_style = if focus == Focus::Context {
                Style::default().fg(Color::Yellow)
            } else {
                Style::default()
            };
            let side = Paragraph::new(context_text)
                .block(Block::default().borders(Borders::ALL).title("Context").style(context_style))
                .wrap(Wrap { trim: false });
            frame.render_widget(side, right_chunks[1]);

            let (input_label, input_value) = match focus {
                Focus::Chat => ("Chat Input [Tab to switch]".to_string(), input.as_str()),
                Focus::Terminal => ("Terminal Input [Tab to switch]".to_string(), terminal_input.as_str()),
                Focus::Context => ("Context Panel [Tab to switch]".to_string(), ""),
            };

            let input_style = if confirm_command.is_some() {
                Style::default().fg(Color::Red)
            } else if focus == Focus::Chat {
                Style::default().fg(Color::Yellow)
            } else {
                Style::default().fg(Color::Cyan)
            };
            let input = Paragraph::new(format!("> {input_value}"))
                .style(input_style)
                .block(Block::default().borders(Borders::ALL).title(input_label));
            frame.render_widget(input, layout[1]);

            let status_text = build_status_line(
                &health_status,
                health_latency_ms,
                state.session_id.as_deref(),
                focus,
                auto_approve,
                mode,
                pending_message_idx.is_some(),
            );
    let status_style = match health_status.as_str() {
                "ok" => Style::default().fg(Color::Green),
                "error" => Style::default().fg(Color::Red),
                _ => Style::default().fg(Color::Gray),
            };
            let status = Paragraph::new(status_text).style(status_style);
            frame.render_widget(status, layout[2]);

            if let Some(msg) = flash_message.as_deref() {
                let flash = Paragraph::new(msg)
                    .style(Style::default().fg(Color::Green));
                frame.render_widget(flash, layout[3]);
            } else if key_debug {
                let debug = Paragraph::new(format!("Key: {last_key}"))
                    .style(Style::default().fg(Color::Gray));
                frame.render_widget(debug, layout[3]);
            } else {
                let banner = Paragraph::new("");
                frame.render_widget(banner, layout[3]);
            }

            if action_mode == ActionMode::On {
                let hint = Paragraph::new("Action mode: Up/Down select, Enter run, Esc exit")
                    .style(Style::default().fg(Color::Magenta));
                frame.render_widget(hint, layout[4]);
            } else {
                let banner = Paragraph::new("Ctrl-S: settings/help")
                    .style(Style::default().fg(Color::Gray));
                frame.render_widget(banner, layout[4]);
            }

            if show_help {
                let help = Paragraph::new(help_text())
                    .block(Block::default().borders(Borders::ALL).title("Help"))
                    .wrap(Wrap { trim: false })
                    .style(Style::default().fg(Color::Cyan).bg(Color::Black));
                let area = centered_rect(70, 70, frame.size());
                frame.render_widget(Clear, area);
                frame.render_widget(help, area);
            }

            if show_command_palette {
                let palette = Paragraph::new(command_palette_text(&command_palette_input))
                    .block(Block::default().borders(Borders::ALL).title("Command Palette"))
                    .wrap(Wrap { trim: false })
                    .style(Style::default().fg(Color::Magenta).bg(Color::Black));
                let area = centered_rect(60, 40, frame.size());
                frame.render_widget(Clear, area);
                frame.render_widget(palette, area);
            }

            if show_settings {
                let auto_label = if auto_approve { "on" } else { "off" };
                let settings_text = format!(
                    "Settings\n\nAuto-approve: {auto_label}\n\nKeys:\n{}",
                    help_text()
                );
                let panel = Paragraph::new(settings_text)
                    .block(Block::default().borders(Borders::ALL).title("Settings"))
                    .wrap(Wrap { trim: false })
                    .style(Style::default().fg(Color::White).bg(Color::Black));
                let area = centered_rect(70, 70, frame.size());
                frame.render_widget(Clear, area);
                frame.render_widget(panel, area);
            }

            if show_session_list {
                let list_text = if session_summaries.is_empty() {
                    "No sessions found.".to_string()
                } else {
                    session_summaries
                        .iter()
                        .enumerate()
                        .map(|(idx, item)| {
                            let selector = if idx == session_selected { "> " } else { "  " };
                            let short_id = if item.session_id.len() > 8 {
                                &item.session_id[..8]
                            } else {
                                item.session_id.as_str()
                            };
                            format!("{selector}{} [{short_id}]", item.title)
                        })
                        .collect::<Vec<_>>()
                        .join("\n")
                };
                let list = Paragraph::new(list_text)
                    .block(Block::default().borders(Borders::ALL).title("Sessions (Enter switch, N new, R rename, D delete, Esc close)"))
                    .wrap(Wrap { trim: false })
                    .style(Style::default().fg(Color::White).bg(Color::Black));
                let area = centered_rect(60, 50, frame.size());
                frame.render_widget(Clear, area);
                frame.render_widget(list, area);
            }

            if show_session_rename {
                let rename_text = format!("Edit session title:\n> {session_rename_input}");
                let rename = Paragraph::new(rename_text)
                    .block(Block::default().borders(Borders::ALL).title("Rename Session"))
                    .wrap(Wrap { trim: false })
                    .style(Style::default().fg(Color::Yellow).bg(Color::Black));
                let area = centered_rect(50, 20, frame.size());
                frame.render_widget(Clear, area);
                frame.render_widget(rename, area);
            }

            if show_file_picker {
                let error = file_picker_error
                    .as_deref()
                    .map(|e| format!("\nError: {e}"))
                    .unwrap_or_default();
                let picker_text = format!(
                    "Enter file path and press Enter:\n> {file_picker_input}{error}"
                );
                let picker = Paragraph::new(picker_text)
                    .block(Block::default().borders(Borders::ALL).title("Add Context File"))
                    .wrap(Wrap { trim: false })
                    .style(Style::default().fg(Color::Yellow).bg(Color::Black));
                let area = centered_rect(70, 30, frame.size());
                frame.render_widget(Clear, area);
                frame.render_widget(picker, area);
            }

            if show_context_preview {
                let preview_text = context_files
                    .get(context_selected)
                    .map(|f| format!("{}\n\n{}", f.path, f.snippet))
                    .unwrap_or_else(|| "No file selected.".to_string());
                let preview = Paragraph::new(preview_text)
                    .block(Block::default().borders(Borders::ALL).title("Context Preview"))
                    .wrap(Wrap { trim: false })
                    .style(Style::default().fg(Color::White).bg(Color::Black));
                let area = centered_rect(80, 80, frame.size());
                frame.render_widget(Clear, area);
                frame.render_widget(preview, area);
            }

            if let Some(cmd) = confirm_command.as_deref() {
                let yes = "[Yes]";
                let no = "[No]";
                let content = format!("Run this command?\n\n{cmd}\n\n{yes} {no}");
                let confirm = Paragraph::new(content)
                    .block(Block::default().borders(Borders::ALL).title("Confirm"))
                    .wrap(Wrap { trim: false })
                    .style(Style::default().bg(Color::Black));
                let area = centered_rect(60, 30, frame.size());
                confirm_area = Some(area);
                frame.render_widget(Clear, area);
                let yes_start = area.x + 1;
                let yes_end = yes_start + yes.len() as u16;
                let no_start = yes_end + 1;
                let no_end = no_start + no.len() as u16;
                confirm_yes_range = Some((yes_start, yes_end));
                confirm_no_range = Some((no_start, no_end));
                frame.render_widget(confirm, area);
            } else {
                confirm_area = None;
                confirm_yes_range = None;
                confirm_no_range = None;
            }
        })?;

        if last_health_check.elapsed() >= Duration::from_secs(5) {
            let start = Instant::now();
            let res = client.health_check().await;
            let latency = start.elapsed().as_millis();
            match res {
                Ok(()) => {
                    health_status = "ok".to_string();
                    health_latency_ms = Some(latency);
                }
                Err(_) => {
                    health_status = "error".to_string();
                    health_latency_ms = None;
                }
            }
            let _ = metrics::log_event(&MetricEvent {
                ts: metrics::now_ts(),
                user: metrics::current_user(),
                session_id: state.session_id.clone(),
                mode: "system".to_string(),
                action: "health".to_string(),
                latency_ms: Some(latency),
                status: health_status.clone(),
            });
            last_health_check = Instant::now();
        }

        let timeout = tick_rate.saturating_sub(last_tick.elapsed());
        if event::poll(timeout)? {
            let ev = event::read()?;
            match ev {
                Event::Key(key) => {
                if key.kind != KeyEventKind::Press {
                        continue;
                }
                if key_debug {
                    last_key = format!("{:?}", key);
                }
                if should_quit(&key) {
                    return Ok(());
                }

                    if confirm_command.is_some() {
                        match key.code {
                            KeyCode::Char('y') | KeyCode::Char('Y') => {
                                if let Some(cmd) = confirm_command.take() {
                                    send_terminal_command(&mut pty_terminal, &cmd);
                                }
                            }
                            KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => {
                                confirm_command = None;
                            }
                            _ => {}
                        }
                        continue;
                    }

                    if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('g') {
                        action_mode = if action_mode == ActionMode::Off {
                            ActionMode::On
                        } else {
                            ActionMode::Off
                        };
                        continue;
                    }

                    if action_mode == ActionMode::On {
                        if action_index >= chat_actions.len() {
                            action_index = 0;
                        }
                        match key.code {
                            KeyCode::Esc => {
                                action_mode = ActionMode::Off;
                            }
                            KeyCode::Up => {
                                if action_index > 0 {
                                    action_index -= 1;
                                }
                            }
                            KeyCode::Down => {
                                let max_idx = chat_actions.len().saturating_sub(1);
                                if action_index < max_idx {
                                    action_index += 1;
                                }
                            }
                            KeyCode::Enter => {
                                if let Some(cmd) = chat_actions.get(action_index).map(|c| c.command.as_str()) {
                                    if confirm_command.is_none() {
                                        if auto_approve {
                                            if is_safe_command(cmd, &auto_approve_allowlist) {
                                                send_terminal_command(&mut pty_terminal, cmd);
                                                flash_message = Some("Ran command".to_string());
                                                flash_until = Some(Instant::now() + Duration::from_secs(2));
                                            } else {
                                                confirm_command = Some(cmd.to_string());
                                            }
                                        } else {
                                            confirm_command = Some(cmd.to_string());
                                        }
                                    }
                                }
                            }
                            _ => {}
                        }
                        continue;
                    }

                    if show_session_rename {
                        match key.code {
                            KeyCode::Esc => {
                                show_session_rename = false;
                                session_rename_input.clear();
                            }
                            KeyCode::Enter => {
                                if let Some(item) = session_summaries.get(session_selected) {
                                    if let Some(mut loaded) = session::load_session(&item.session_id) {
                                        let trimmed = session_rename_input.trim();
                                        if !trimmed.is_empty() {
                                            loaded.title = Some(trimmed.to_string());
                                            let _ = session::save_session(&item.session_id, &loaded);
                                            if state.session_id.as_deref() == Some(&item.session_id) {
                                                state.title = loaded.title.clone();
                                                let _ = session::save_last(&state);
                                            }
                                        }
                                    }
                                }
                                session_summaries = session::list_session_summaries(20).unwrap_or_default();
                                show_session_rename = false;
                                session_rename_input.clear();
                            }
                            KeyCode::Backspace => {
                                session_rename_input.pop();
                            }
                            KeyCode::Char(ch) => {
                                session_rename_input.push(ch);
                            }
                            _ => {}
                        }
                        continue;
                    }

                    if show_settings {
                        match key.code {
                            KeyCode::Esc => {
                                show_settings = false;
                            }
                            KeyCode::Char('a') | KeyCode::Char('A') => {
                                auto_approve = !auto_approve;
                            }
                            _ => {}
                        }
                        continue;
                    }

                    if show_session_list {
                        match key.code {
                            KeyCode::Esc => {
                                show_session_list = false;
                            }
                            KeyCode::Up => {
                                if session_selected > 0 {
                                    session_selected -= 1;
                                }
                            }
                            KeyCode::Down => {
                                let max_idx = session_summaries.len().saturating_sub(1);
                                if session_selected < max_idx {
                                    session_selected += 1;
                                }
                            }
                            KeyCode::Enter => {
                                if let Some(item) = session_summaries.get(session_selected) {
                                    if let Some(loaded) = session::load_session(&item.session_id) {
                                        state = loaded;
                                        pending_message_idx = None;
                                        pending_user_input = None;
                                        chat_user_scrolled = false;
                                        chat_scroll = build_chat_lines(&state.messages, None)
                                            .0
                                            .len()
                                            .saturating_sub(chat_max_lines);
                                        let _ = session::save_last(&state);
                                    }
                                }
                                show_session_list = false;
                            }
                            KeyCode::Char('n') | KeyCode::Char('N') => {
                                state = SessionState::default();
                                pending_message_idx = None;
                                pending_user_input = None;
                                chat_user_scrolled = false;
                                chat_scroll = 0;
                                let _ = session::save_last(&state);
                                show_session_list = false;
                            }
                            KeyCode::Char('d') | KeyCode::Char('D') => {
                                if let Some(item) = session_summaries.get(session_selected) {
                                    let _ = session::delete_session(&item.session_id);
                                    if state.session_id.as_deref() == Some(&item.session_id) {
                                        state = SessionState::default();
                                        let _ = session::save_last(&state);
                                    }
                                }
                                session_summaries = session::list_session_summaries(20).unwrap_or_default();
                                if session_selected >= session_summaries.len() {
                                    session_selected = session_summaries.len().saturating_sub(1);
                                }
                            }
                            KeyCode::Char('r') | KeyCode::Char('R') => {
                                if let Some(item) = session_summaries.get(session_selected) {
                                    session_rename_input = item.title.clone();
                                    show_session_rename = true;
                                }
                            }
                            _ => {}
                        }
                        continue;
                    }

                    if show_file_picker && key.code == KeyCode::Tab {
                        let completion = complete_path(
                            &file_picker_input,
                            &context_allow_prefix,
                            terminal_cwd.as_deref(),
                        );
                        if let Some((next_value, message)) = completion {
                            file_picker_input = next_value;
                            file_picker_error = message;
                        } else {
                            file_picker_error = Some("no matches".to_string());
                        }
                        continue;
                    }

                    match key.code {
                    KeyCode::Tab => {
                        if confirm_command.is_none() {
                            focus = match focus {
                                Focus::Chat => Focus::Terminal,
                                Focus::Terminal => Focus::Context,
                                Focus::Context => Focus::Chat,
                            };
                        }
                    }
                    KeyCode::Char('h') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                        show_help = !show_help;
                    }
                    KeyCode::Char('p') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                        show_command_palette = !show_command_palette;
                        command_palette_input.clear();
                    }
                    KeyCode::Char('k') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                        key_debug = !key_debug;
                        if !key_debug {
                            last_key.clear();
                        }
                    }
                    KeyCode::Char('s') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                        show_settings = !show_settings;
                    }
                    KeyCode::Char('f') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                        show_file_picker = !show_file_picker;
                        file_picker_input.clear();
                        file_picker_error = None;
                        if show_file_picker {
                            refresh_terminal_cwd(&mut pty_terminal, &mut terminal_cwd);
                            if let Some(cwd) = terminal_cwd.as_deref() {
                                file_picker_input = format!("{}/", cwd.trim_end_matches('/'));
                            }
                        }
                    }
                    KeyCode::Char('e') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                        if !context_files.is_empty() {
                            let idx = context_selected.min(context_files.len() - 1);
                            context_files[idx].enabled = !context_files[idx].enabled;
                            let _ = save_persisted_context(&context_files);
                        }
                    }
                    KeyCode::Char('x') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                        if !context_files.is_empty() {
                            let idx = context_selected.min(context_files.len() - 1);
                            context_files.remove(idx);
                            if context_selected >= context_files.len() && !context_files.is_empty() {
                                context_selected = context_files.len() - 1;
                            }
                            let _ = save_persisted_context(&context_files);
                        }
                    }
                    KeyCode::Char('v') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                        show_context_preview = !show_context_preview;
                    }
                    KeyCode::Char('l') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                        show_session_list = !show_session_list;
                        if show_session_list {
                            session_summaries = session::list_session_summaries(20).unwrap_or_default();
                            session_selected = 0;
                        }
                    }
                    KeyCode::Char('t') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                        mode = if mode == Mode::Chat { Mode::Agent } else { Mode::Chat };
                    }
                    KeyCode::Char('a') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                        auto_approve = !auto_approve;
                    }
                    KeyCode::Char('r') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                        if confirm_command.is_none() {
                            if auto_approve {
                                if let Some(cmd) = last_command.as_deref() {
                                    if is_safe_command(cmd, &auto_approve_allowlist) {
                                        send_terminal_command(&mut pty_terminal, cmd);
                                    } else {
                                        confirm_command = Some(cmd.to_string());
                                    }
                                }
                            } else {
                                confirm_command = last_command.clone();
                            }
                            input.clear();
                        }
                    }
                    KeyCode::Enter => {
                        if show_command_palette {
                            handle_command_palette(
                                &command_palette_input,
                                &mut show_command_palette,
                                &mut show_help,
                                &mut auto_approve,
                                &mut focus,
                                &mut mode,
                                &mut state,
                                &mut context_files,
                                &mut input,
                                &mut terminal_input,
                            );
                            command_palette_input.clear();
                            continue;
                        }
                        if show_file_picker {
                            if let Some(entry) = try_add_context_file(&file_picker_input, &context_allow_prefix) {
                                context_files.push(entry);
                                let _ = save_persisted_context(&context_files);
                                file_picker_input.clear();
                                file_picker_error = None;
                                show_file_picker = false;
                            } else {
                                file_picker_error = Some("invalid path or unreadable file".to_string());
                            }
                            continue;
                        }
                        if show_context_preview {
                            show_context_preview = false;
                            continue;
                        }
                        match focus {
                            Focus::Chat => {
                                let trimmed = input.trim();
                                if !trimmed.is_empty() {
                                    if pending_message_idx.is_some() {
                                        input.clear();
                                        continue;
                                    }
                                    chat_history.push(trimmed.to_string());
                                    chat_history_idx = None;
                                    if let Some(cmd) = trimmed.strip_prefix("/term ") {
                                        let cmd = cmd.trim();
                                        if !cmd.is_empty() {
                                            if auto_approve {
                                                if is_safe_command(cmd, &auto_approve_allowlist) {
                                                    send_terminal_command(&mut pty_terminal, cmd);
                                                } else {
                                                    confirm_command = Some(cmd.to_string());
                                                }
                                            } else {
                                                confirm_command = Some(cmd.to_string());
                                            }
                                            input.clear();
                                            continue;
                                        }
                                    }
                                    if state.title.is_none() {
                                        state.title = Some(make_title(trimmed));
                                    }
                                    if mode == Mode::Agent {
                                        refresh_terminal_cwd(&mut pty_terminal, &mut terminal_cwd);
                                    }
                                    state.messages.push(Message {
                                        role: Role::User,
                                        content: trimmed.to_string(),
                                    });
                                    pending_user_input = Some(trimmed.to_string());

                                    let req = ChatRequest {
                                        session_id: state.session_id.clone(),
                                        user_input: trimmed.to_string(),
                                        mode: if mode == Mode::Chat { "chat".to_string() } else { "agent".to_string() },
                                        context: Some(build_chat_context(&context_files)),
                                        terminal_cwd: terminal_cwd.clone(),
                                        tool_call: None,
                                        tool_result: None,
                                    };

                                    let start = Instant::now();
                                    let client = client.clone();
                                    let tx = tx.clone();
                                    let pending_idx = state.messages.len();
                                    state.messages.push(Message {
                                        role: Role::Assistant,
                                        content: "Thinking...".to_string(),
                                    });
                                    pending_message_idx = Some(pending_idx);
                                    if !chat_user_scrolled {
                                        chat_scroll = build_chat_lines(&state.messages, None)
                                            .0
                                            .len()
                                            .saturating_sub(chat_max_lines);
                                    }
                                    tokio::spawn(async move {
                                        match client.chat(&req).await {
                                            Ok(resp) => {
                                                let _ = tx.send(ChatEvent::Ok {
                                                    reply: resp.reply,
                                                    session_id: resp.session_id,
                                                    latency_ms: start.elapsed().as_millis(),
                                                    tool_request: resp.tool_request,
                                                });
                                            }
                                            Err(err) => {
                                                let _ = tx.send(ChatEvent::Err {
                                                    error: err.to_string(),
                                                    latency_ms: start.elapsed().as_millis(),
                                                });
                                            }
                                        }
                                    });
                                }
                                input.clear();
                            }
                            Focus::Terminal => {
                                let trimmed = terminal_input.trim();
                                if !trimmed.is_empty() {
                                    term_history.push(trimmed.to_string());
                                    term_history_idx = None;
                                    send_terminal_command(&mut pty_terminal, trimmed);
                                }
                                terminal_input.clear();
                            }
                            Focus::Context => {}
                        }
                    }
                    KeyCode::Backspace => {
                        if confirm_command.is_none() {
                            if show_command_palette {
                                command_palette_input.pop();
                            } else if show_file_picker {
                                file_picker_input.pop();
                            } else if show_session_list {
                                // No input while session list is open.
                            } else {
                                match focus {
                                    Focus::Chat => {
                                        input.pop();
                                    }
                                    Focus::Terminal => {
                                        terminal_input.pop();
                                    }
                                    Focus::Context => {}
                                }
                            }
                        } else {
                            input.pop();
                        }
                    }
                    KeyCode::Char(ch) => {
                        let ctrl_u = (key.modifiers.contains(KeyModifiers::CONTROL) && ch == 'u') || ch == '\u{15}';
                        let ctrl_d = (key.modifiers.contains(KeyModifiers::CONTROL) && ch == 'd') || ch == '\u{04}';
                        if ctrl_u {
                            match focus {
                                Focus::Chat => {
                                    let step = chat_max_lines.saturating_sub(1).max(1);
                                    chat_scroll = chat_scroll.saturating_sub(step);
                                    chat_user_scrolled = true;
                                }
                                Focus::Terminal => {
                                    let step = term_max_lines.saturating_sub(1).max(1);
                                    term_scroll = term_scroll.saturating_sub(step);
                                    term_user_scrolled = true;
                                }
                                Focus::Context => {}
                            }
                            continue;
                        }
                        if ctrl_d {
                            match focus {
                                Focus::Chat => {
                                    let step = chat_max_lines.saturating_sub(1).max(1);
                                    chat_scroll = (chat_scroll + step).min(chat_max_scroll);
                                    chat_user_scrolled = chat_scroll < chat_max_scroll;
                                }
                                Focus::Terminal => {
                                    let step = term_max_lines.saturating_sub(1).max(1);
                                    term_scroll = (term_scroll + step).min(term_max_scroll);
                                    term_user_scrolled = true;
                                }
                                Focus::Context => {}
                            }
                            continue;
                        }
                        if confirm_command.is_none() {
                            if show_command_palette {
                                command_palette_input.push(ch);
                            } else if show_file_picker {
                                file_picker_input.push(ch);
                            } else if show_session_list {
                                // No input while session list is open.
                            } else {
                                match focus {
                                    Focus::Chat => {
                                        input.push(ch);
                                    }
                                    Focus::Terminal => {
                                        terminal_input.push(ch);
                                    }
                                    Focus::Context => {}
                                }
                            }
                        } else {
                            input.push(ch);
                        }
                    }
                    KeyCode::Up => {
                        if confirm_command.is_none() {
                            match focus {
                                Focus::Chat => {
                                    if let Some(next) = history_prev(&chat_history, &mut chat_history_idx) {
                                        input = next;
                                    }
                                }
                                Focus::Terminal => {
                                    if let Some(next) = history_prev(&term_history, &mut term_history_idx) {
                                        terminal_input = next;
                                    }
                                }
                                Focus::Context => {
                                    if context_selected > 0 {
                                        context_selected -= 1;
                                    }
                                }
                            }
                        }
                    }
                    KeyCode::Down => {
                        if confirm_command.is_none() {
                            match focus {
                                Focus::Chat => {
                                    if let Some(next) = history_next(&chat_history, &mut chat_history_idx) {
                                        input = next;
                                    }
                                }
                                Focus::Terminal => {
                                    if let Some(next) = history_next(&term_history, &mut term_history_idx) {
                                        terminal_input = next;
                                    }
                                }
                                Focus::Context => {
                                    let max_idx = context_files.len().saturating_sub(1);
                                    if context_selected < max_idx {
                                        context_selected += 1;
                                    }
                                }
                            }
                        }
                    }
                    KeyCode::PageUp => {
                        match focus {
                            Focus::Chat => {
                                let step = chat_max_lines.saturating_sub(1).max(1);
                                chat_scroll = chat_scroll.saturating_sub(step);
                                chat_user_scrolled = true;
                            }
                            Focus::Terminal => {
                                let step = term_max_lines.saturating_sub(1).max(1);
                                term_scroll = term_scroll.saturating_sub(step);
                                term_user_scrolled = true;
                            }
                            Focus::Context => {}
                        }
                    }
                    KeyCode::PageDown => {
                        match focus {
                            Focus::Chat => {
                                let step = chat_max_lines.saturating_sub(1).max(1);
                                chat_scroll = (chat_scroll + step).min(chat_max_scroll);
                                chat_user_scrolled = chat_scroll < chat_max_scroll;
                            }
                            Focus::Terminal => {
                                let step = term_max_lines.saturating_sub(1).max(1);
                                term_scroll = (term_scroll + step).min(term_max_scroll);
                                term_user_scrolled = term_scroll < term_max_scroll;
                            }
                            Focus::Context => {}
                        }
                    }
                    KeyCode::Home => {
                        match focus {
                            Focus::Chat => {
                                chat_scroll = 0;
                                chat_user_scrolled = true;
                            }
                            Focus::Terminal => {
                                term_scroll = 0;
                                term_user_scrolled = true;
                            }
                            Focus::Context => {}
                        }
                    }
                    KeyCode::End => {
                        match focus {
                            Focus::Chat => {
                                chat_scroll = chat_max_scroll;
                                chat_user_scrolled = false;
                            }
                            Focus::Terminal => {
                                term_scroll = term_max_scroll;
                                term_user_scrolled = false;
                            }
                            Focus::Context => {}
                        }
                    }
                    _ => {}
                }
                }
                Event::Mouse(mouse) => {
                    if mouse.kind == MouseEventKind::Down(MouseButton::Left) {
                        if let (Some(area), Some((ys, ye)), Some((ns, ne))) =
                            (confirm_area, confirm_yes_range, confirm_no_range)
                        {
                            if mouse.row >= area.y
                                && mouse.row < area.y + area.height
                                && mouse.column >= area.x
                                && mouse.column < area.x + area.width
                            {
                                if mouse.column >= ys && mouse.column < ye {
                                    if let Some(cmd) = confirm_command.take() {
                                        send_terminal_command(&mut pty_terminal, &cmd);
                                    }
                                    continue;
                                }
                                if mouse.column >= ns && mouse.column < ne {
                                    confirm_command = None;
                                    continue;
                                }
                            }
                        }
                        if let Some(hit) = hit_test_chat_action(
                            &chat_actions,
                            mouse.row,
                            mouse.column,
                            chat_area,
                            chat_scroll,
                        ) {
                            if confirm_command.is_none() {
                                if auto_approve {
                                    if is_safe_command(&hit.command, &auto_approve_allowlist) {
                                        send_terminal_command(&mut pty_terminal, &hit.command);
                                        flash_message = Some("Ran command".to_string());
                                        flash_until = Some(Instant::now() + Duration::from_secs(2));
                                    } else {
                                        confirm_command = Some(hit.command);
                                    }
                                } else {
                                    confirm_command = Some(hit.command);
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
        }

        if last_tick.elapsed() >= tick_rate {
            last_tick = Instant::now();
            if let Some(idx) = pending_message_idx {
                if idx < state.messages.len() {
                    let frame = spinner_frames[spinner_idx % spinner_frames.len()];
                    state.messages[idx].content = format!("Thinking {frame}");
                    spinner_idx = spinner_idx.wrapping_add(1);
                }
            }
        }

        if let Some(until) = flash_until {
            if Instant::now() >= until {
                flash_message = None;
                flash_until = None;
            }
        }

        pty_terminal.drain_output();
        if !term_user_scrolled {
            term_scroll = pty_terminal.all_lines().len().saturating_sub(term_max_lines);
        }

        while let Ok(event) = rx.try_recv() {
            match event {
                ChatEvent::Ok {
                    reply,
                    session_id,
                    latency_ms,
                    tool_request,
                } => {
                    if state.session_id.is_none() {
                        state.session_id = session_id;
                    }
                    if let Some(tool) = tool_request {
                        if let Some(idx) = pending_message_idx {
                            if idx < state.messages.len() {
                                state.messages[idx].content =
                                    format!("Running tool: {} ...", tool.tool);
                            }
                        }
                        let tool_output = run_agent_tool(
                            &mut pty_terminal,
                            &tool,
                            &mut terminal_cwd,
                            
                        );
                        let user_input = pending_user_input
                            .clone()
                            .unwrap_or_else(|| "".to_string());
                        let req = ChatRequest {
                            session_id: state.session_id.clone(),
                            user_input,
                            mode: "agent".to_string(),
                            context: Some(build_chat_context(&context_files)),
                            terminal_cwd: terminal_cwd.clone(),
                            tool_call: Some(tool.clone()),
                            tool_result: Some(tool_output),
                        };
                        let client = client.clone();
                        let tx = tx.clone();
                        let start = Instant::now();
                        tokio::spawn(async move {
                            match client.chat(&req).await {
                                Ok(resp) => {
                                    let _ = tx.send(ChatEvent::Ok {
                                        reply: resp.reply,
                                        session_id: resp.session_id,
                                        latency_ms: start.elapsed().as_millis(),
                                        tool_request: resp.tool_request,
                                    });
                                }
                                Err(err) => {
                                    let _ = tx.send(ChatEvent::Err {
                                        error: err.to_string(),
                                        latency_ms: start.elapsed().as_millis(),
                                    });
                                }
                            }
                        });
                        continue;
                    }

                    if let Some(idx) = pending_message_idx.take() {
                        if idx < state.messages.len() {
                            state.messages[idx].content = reply.clone();
                        } else {
                            state.messages.push(Message {
                                role: Role::Assistant,
                                content: reply.clone(),
                            });
                        }
                    } else {
                        state.messages.push(Message {
                            role: Role::Assistant,
                            content: reply.clone(),
                        });
                    }
                    pending_user_input = None;
                    last_command = extract_command(&reply);
                    if !chat_user_scrolled {
                        chat_scroll = build_chat_lines(&state.messages, None)
                            .0
                            .len()
                            .saturating_sub(chat_max_lines);
                    }
                    let _ = metrics::log_event(&MetricEvent {
                        ts: metrics::now_ts(),
                        user: metrics::current_user(),
                        session_id: state.session_id.clone(),
                        mode: "chat".to_string(),
                        action: "chat_send".to_string(),
                        latency_ms: Some(latency_ms),
                        status: "ok".to_string(),
                    });
                    let _ = session::save_last(&state);
                }
                ChatEvent::Err { error, latency_ms } => {
                    let msg = format!("Error: {error}");
                    if let Some(idx) = pending_message_idx.take() {
                        if idx < state.messages.len() {
                            state.messages[idx].content = msg.clone();
                        } else {
                            state.messages.push(Message {
                                role: Role::Assistant,
                                content: msg.clone(),
                            });
                        }
                    } else {
                        state.messages.push(Message {
                            role: Role::Assistant,
                            content: msg.clone(),
                        });
                    }
                    let _ = metrics::log_event(&MetricEvent {
                        ts: metrics::now_ts(),
                        user: metrics::current_user(),
                        session_id: state.session_id.clone(),
                        mode: "chat".to_string(),
                        action: "chat_send".to_string(),
                        latency_ms: Some(latency_ms),
                        status: "error".to_string(),
                    });
                    let _ = session::save_last(&state);
                    if !chat_user_scrolled {
                        chat_scroll = build_chat_lines(&state.messages, None)
                            .0
                            .len()
                            .saturating_sub(chat_max_lines);
                    }
                }
            }
        }
    }
}

fn should_quit(key: &KeyEvent) -> bool {
    key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c')
}

fn build_chat_lines(
    messages: &[Message],
    selected_line: Option<usize>,
) -> (Vec<Line<'static>>, Vec<ChatAction>) {
    let mut lines: Vec<Line> = Vec::new();
    let mut actions: Vec<ChatAction> = Vec::new();
    for msg in messages {
        let mut in_code = false;
        let (prefix, style) = match msg.role {
            Role::User => ("You: ", Style::default().fg(Color::Green)),
            Role::Assistant => ("Assist: ", Style::default().fg(Color::Cyan)),
        };

        for (idx, line) in msg.content.lines().enumerate() {
            if line.trim().starts_with("```") {
                in_code = !in_code;
                continue;
            }
            let line_style = if in_code {
                Style::default().fg(Color::Yellow)
            } else {
                Style::default()
            };
            let mut spans: Vec<Span> = Vec::new();
            if idx == 0 {
                spans.push(Span::styled(prefix.to_string(), style));
                spans.push(Span::styled(line.to_string(), line_style));
            } else {
                spans.push(Span::styled(format!("  {line}"), line_style));
            }
            lines.push(Line::from(spans));

            if in_code && !line.trim().is_empty() {
                let cmd = line.trim().trim_start_matches("$ ").to_string();
                let run_text = "[Run]";
                let line_idx = lines.len();
                let selected = Some(line_idx) == selected_line;
                let selector_style = if selected {
                    Style::default().fg(Color::Magenta)
                } else {
                    Style::default()
                };
                let selector = if selected { "> " } else { "  " };
                let mut action_spans: Vec<Span> = Vec::new();
                action_spans.push(Span::styled(selector, selector_style));
                action_spans.push(Span::raw("  "));
                let run_start = action_spans.iter().map(|s| s.content.len() as u16).sum::<u16>();
                action_spans.push(Span::styled(run_text, Style::default().fg(Color::Green)));
                let run_end = run_start + run_text.len() as u16;
                actions.push(ChatAction {
                    line_idx,
                    run_range: (run_start, run_end),
                    command: cmd,
                });
                lines.push(Line::from(action_spans));
            }
        }
        lines.push(Line::from(Span::raw("")));
    }
    (lines, actions)
}

fn hit_test_chat_action(
    actions: &[ChatAction],
    row: u16,
    col: u16,
    chat_area: Rect,
    chat_scroll: usize,
) -> Option<ActionHit> {
    if row <= chat_area.y || row >= chat_area.y + chat_area.height {
        return None;
    }
    let line_idx = row.saturating_sub(chat_area.y + 1) as usize + chat_scroll;
    let col_idx = col.saturating_sub(chat_area.x + 1);
    for action in actions {
        if action.line_idx == line_idx {
            if col_idx >= action.run_range.0 && col_idx < action.run_range.1 {
                return Some(ActionHit {
                    command: action.command.clone(),
                });
            }
        }
    }
    None
}

fn run_agent_tool(
    pty_terminal: &mut TerminalPane,
    tool: &ToolRequest,
    _terminal_cwd: &mut Option<String>,
) -> String {
    let cmd = match tool.tool.as_str() {
        "pwd" => "pwd".to_string(),
        "list_dir" => {
            let path = tool.path.clone().unwrap_or_else(|| ".".to_string());
            format!("ls -a {}", shell_quote(&path))
        }
        "read_file" => {
            let path = tool.path.clone().unwrap_or_else(|| ".".to_string());
            format!("sed -n '1,200p' {}", shell_quote(&path))
        }
        _ => {
            return format!("error: unknown tool '{}'", tool.tool);
        }
    };
    match pty_terminal.run_command_capture(&cmd, Duration::from_secs(6)) {
        Ok(output) => output,
        Err(err) => format!("error: {err}"),
    }
}

fn shell_quote(input: &str) -> String {
    if input.is_empty() {
        return "''".to_string();
    }
    let escaped = input.replace('\'', "'\\''");
    format!("'{}'", escaped)
}

fn refresh_terminal_cwd(pty_terminal: &mut TerminalPane, terminal_cwd: &mut Option<String>) {
    match pty_terminal.run_command_capture("pwd", Duration::from_secs(2)) {
        Ok(output) => {
            let line = output
                .lines()
                .rev()
                .find(|line| line.trim().starts_with('/'))
                .map(|line| line.trim().to_string());
            if let Some(path) = line {
                *terminal_cwd = Some(path);
            }
        }
        Err(_) => {}
    }
}

fn complete_path(
    input: &str,
    allow_prefix: &[String],
    cwd: Option<&str>,
) -> Option<(String, Option<String>)> {
    let trimmed = input.trim();
    let base = if trimmed.is_empty() {
        cwd?.to_string()
    } else {
        trimmed.to_string()
    };
    let expanded = expand_path(&base, cwd)?;
    let ends_with_slash = base.ends_with('/');
    let path = PathBuf::from(&expanded);
    let (dir, partial) = if ends_with_slash {
        (path, "".to_string())
    } else {
        let parent = path.parent()?.to_path_buf();
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
        (parent, name)
    };
    let dir_str = dir.to_string_lossy().to_string();
    if !allow_prefix.is_empty() && !allow_prefix.iter().any(|p| dir_str.starts_with(p)) {
        return Some((input.to_string(), Some("path not allowed".to_string())));
    }

    let mut matches: Vec<(String, bool)> = Vec::new();
    let mut total = 0usize;
    if let Ok(entries) = fs::read_dir(&dir) {
        for entry in entries.flatten() {
            total += 1;
            if total > 400 {
                break;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            if !name.starts_with(&partial) {
                continue;
            }
            let is_dir = entry.file_type().map(|ft| ft.is_dir()).unwrap_or(false);
            matches.push((name, is_dir));
        }
    }
    if matches.is_empty() {
        return None;
    }

    if matches.len() == 1 {
        let (name, is_dir) = &matches[0];
        let mut next = dir.join(name).to_string_lossy().to_string();
        if *is_dir && !next.ends_with('/') {
            next.push('/');
        }
        return Some((next, None));
    }

    let names: Vec<String> = matches.iter().map(|(n, _)| n.clone()).collect();
    let prefix = common_prefix(&names);
    if prefix.len() > partial.len() {
        let mut next = dir.join(&prefix).to_string_lossy().to_string();
        if matches.iter().all(|(n, is_dir)| *is_dir && n == &prefix) && !next.ends_with('/') {
            next.push('/');
        }
        return Some((next, Some(format!("{} matches", matches.len()))));
    }
    Some((input.to_string(), Some(format!("{} matches", matches.len()))))
}

fn expand_path(input: &str, cwd: Option<&str>) -> Option<String> {
    if input.starts_with("~/") || input == "~" {
        let home = std::env::var("HOME").ok()?;
        if input == "~" {
            return Some(home);
        }
        return Some(Path::new(&home).join(&input[2..]).to_string_lossy().to_string());
    }
    if Path::new(input).is_absolute() {
        return Some(input.to_string());
    }
    let base = cwd
        .map(PathBuf::from)
        .or_else(|| std::env::var("HOME").ok().map(PathBuf::from))?;
    Some(base.join(input).to_string_lossy().to_string())
}

fn common_prefix(values: &[String]) -> String {
    if values.is_empty() {
        return String::new();
    }
    let mut prefix = values[0].clone();
    for value in values.iter().skip(1) {
        let mut next = String::new();
        for (a, b) in prefix.chars().zip(value.chars()) {
            if a == b {
                next.push(a);
            } else {
                break;
            }
        }
        prefix = next;
        if prefix.is_empty() {
            break;
        }
    }
    prefix
}

fn send_terminal_command(
    pty_terminal: &mut TerminalPane,
    cmd: &str,
) {
    let _ = pty_terminal.write_line(cmd);
}

fn build_status_line(
    status: &str,
    latency_ms: Option<u128>,
    session_id: Option<&str>,
    focus: Focus,
    auto_approve: bool,
    _mode: Mode,
    thinking: bool,
) -> String {
    let latency = latency_ms
        .map(|ms| format!("{ms}ms"))
        .unwrap_or_else(|| "-".to_string());
    let session = session_id.unwrap_or("-");
    let focus_label = match focus {
        Focus::Chat => "chat",
        Focus::Terminal => "terminal",
        Focus::Context => "context",
    };
    let approve = if auto_approve { "auto-approve:on" } else { "auto-approve:off" };
    let approve_hint = if auto_approve { "approved:session" } else { "approved:per-cmd" };
    let think = if thinking { "thinking:on" } else { "thinking:off" };
    format!(
        "backend: {status} | latency: {latency} | session: {session} | focus: {focus_label} | {approve} | {approve_hint} | {think}"
    )
}

fn extract_command(reply: &str) -> Option<String> {
    let mut in_code = false;
    for line in reply.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("```") {
            in_code = !in_code;
            continue;
        }
        if trimmed.starts_with("$ ") {
            return Some(trimmed.trim_start_matches("$ ").to_string());
        }
        if in_code && !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    None
}

fn make_title(input: &str) -> String {
    input.trim().chars().take(60).collect()
}

fn help_text() -> &'static str {
    "Keys:\n\
Tab: switch focus (chat/terminal/context)\n\
Ctrl-G: action mode (commands)\n\
Ctrl-A: toggle auto-approve (session)\n\
Ctrl-R: run last suggested command\n\
Ctrl-E: toggle selected context file\n\
Ctrl-X: remove selected context file\n\
Ctrl-H: toggle help\n\
Ctrl-P: command palette\n\
Ctrl-S: settings panel\n\
Ctrl-K: toggle key debug\n\
Ctrl-T: toggle agent mode\n\
Ctrl-L: list recent sessions\n\
Ctrl-F: add context file\n\
Ctrl-V: preview selected context file\n\
Ctrl-U/Ctrl-D: scroll active pane up/down\n\
Up/Down: input history (per pane)\n\
Action mode: Up/Down select, Enter to execute\n\
PageUp/PageDown: scroll active pane\n\
Home/End: jump to top/bottom\n\
 Ctrl-C: quit\n\
\n\
Chat:\n\
/term <cmd>  send command to terminal (confirm if not auto-approved)\n\
Sessions:\n\
Enter: switch session (when list open)\n\
N: new session, R: rename, D: delete, Esc: close\n\
File picker:\n\
Tab: autocomplete path\n\
"
}

fn centered_rect(percent_x: u16, percent_y: u16, r: ratatui::layout::Rect) -> ratatui::layout::Rect {
    let popup_layout = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage((100 - percent_y) / 2),
            Constraint::Percentage(percent_y),
            Constraint::Percentage((100 - percent_y) / 2),
        ])
        .split(r);
    let vertical = popup_layout[1];
    let horizontal_layout = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - percent_x) / 2),
            Constraint::Percentage(percent_x),
            Constraint::Percentage((100 - percent_x) / 2),
        ])
        .split(vertical);
    horizontal_layout[1]
}

#[derive(Debug, Clone)]
struct ContextFile {
    path: String,
    snippet: String,
    enabled: bool,
    meta: ContextMeta,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ContextEntry {
    path: String,
    enabled: bool,
}

#[derive(Debug, Clone)]
struct ContextMeta {
    size_bytes: u64,
    modified: String,
}

fn try_add_context_file(path_input: &str, allow_prefix: &[String]) -> Option<ContextFile> {
    let path = path_input.trim();
    if path.is_empty() {
        return None;
    }
    if !allow_prefix.iter().any(|p| path.starts_with(p)) {
        return None;
    }
    let metadata = fs::metadata(path).ok()?;
    let modified = metadata.modified().ok().and_then(format_time).unwrap_or_else(|| "-".to_string());
    let content = fs::read_to_string(path).ok()?;
    let snippet = content
        .lines()
        .take(40)
        .collect::<Vec<_>>()
        .join("\n");
    let snippet = redact_secrets(&snippet);
    Some(ContextFile {
        path: path.to_string(),
        snippet,
        enabled: true,
        meta: ContextMeta {
            size_bytes: metadata.len(),
            modified,
        },
    })
}

fn load_persisted_context(allow_prefix: &[String]) -> Vec<ContextFile> {
    let entries = read_context_entries().unwrap_or_default();
    let mut items = Vec::new();
    for entry in entries {
        if let Some(mut file) = try_add_context_file(&entry.path, allow_prefix) {
            file.enabled = entry.enabled;
            items.push(file);
        }
    }
    items
}

fn read_context_entries() -> Option<Vec<ContextEntry>> {
    let path = context_store_path().ok()?;
    let data = fs::read_to_string(path).ok()?;
    serde_json::from_str(&data).ok()
}

fn save_persisted_context(files: &[ContextFile]) -> Result<()> {
    let path = context_store_path()?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let entries: Vec<ContextEntry> = files
        .iter()
        .map(|f| ContextEntry {
            path: f.path.clone(),
            enabled: f.enabled,
        })
        .collect();
    let data = serde_json::to_string_pretty(&entries)?;
    fs::write(path, data)?;
    Ok(())
}

fn context_store_path() -> Result<PathBuf> {
    let base = dirs::config_dir()
        .ok_or_else(|| anyhow::anyhow!("config dir not found"))?
        .join("h2-assist");
    Ok(base.join("context.json"))
}

fn build_context_text(
    files: &[ContextFile],
    selected: usize,
    max_lines: usize,
) -> Vec<Line<'static>> {
    if files.is_empty() {
        return vec![Line::from("No context files selected.")];
    }
    let mut lines: Vec<Line> = Vec::new();
    for (idx, file) in files.iter().enumerate() {
        let flag = if file.enabled { "[x]" } else { "[ ]" };
        let cursor = if idx == selected { ">" } else { " " };
        let cursor_style = if idx == selected {
            Style::default().fg(Color::Yellow)
        } else {
            Style::default()
        };
        lines.push(Line::from(vec![
            Span::styled(cursor.to_string(), cursor_style),
            Span::raw(" "),
            Span::raw(flag),
            Span::raw(" "),
            Span::raw(file.path.clone()),
            Span::raw(format!(" ({} bytes)", file.meta.size_bytes)),
        ]));
    }
    if max_lines > 0 && lines.len() > max_lines {
        lines.drain(0..lines.len() - max_lines);
    }
    lines
}

fn build_chat_context(files: &[ContextFile]) -> ChatContext {
    ChatContext {
        files: files
            .iter()
            .filter(|f| f.enabled)
            .take(5)
            .map(|f| {
                let snippet = if f.snippet.len() > 2000 {
                    f.snippet[..2000].to_string()
                } else {
                    f.snippet.clone()
                };
                HttpContextFile {
                    path: f.path.clone(),
                    snippet,
                }
            })
            .collect(),
    }
}

fn format_time(time: SystemTime) -> Option<String> {
    let secs = time.duration_since(UNIX_EPOCH).ok()?.as_secs();
    Some(format!("{secs}"))
}

fn redact_secrets(text: &str) -> String {
    let mut redacted = text.to_string();
    let patterns = [
        "AKIA",      // AWS access key prefix
        "ASIA",      // AWS temporary key prefix
        "ghp_",      // GitHub token
        "xoxb-",     // Slack bot token
        "xoxp-",     // Slack user token
        "AIza",      // Google API key
    ];
    for pat in patterns {
        if redacted.contains(pat) {
            redacted = redacted.replace(pat, "[REDACTED]");
        }
    }
    redacted
}

fn history_prev(history: &[String], idx: &mut Option<usize>) -> Option<String> {
    if history.is_empty() {
        return None;
    }
    let next_idx = match idx {
        None => history.len().saturating_sub(1),
        Some(i) if *i > 0 => *i - 1,
        Some(i) => *i,
    };
    *idx = Some(next_idx);
    history.get(next_idx).cloned()
}

fn history_next(history: &[String], idx: &mut Option<usize>) -> Option<String> {
    if history.is_empty() {
        return None;
    }
    let next_idx = match idx {
        None => return None,
        Some(i) if *i + 1 < history.len() => *i + 1,
        Some(_) => {
            *idx = None;
            return Some(String::new());
        }
    };
    *idx = Some(next_idx);
    history.get(next_idx).cloned()
}

fn command_palette_text(input: &str) -> String {
    format!(
        "Type a command and press Enter:\n\
help       toggle help\n\
focus chat focus chat pane\n\
focus term focus terminal pane\n\
auto on    enable auto-approve (session)\n\
auto off   disable auto-approve\n\
mode chat  set chat mode\n\
mode agent set agent mode\n\
save session export session to file\n\
clear session clear chat history\n\
clear context clear selected context files\n\
\n\
> {input}"
    )
}

fn handle_command_palette(
    input: &str,
    show_palette: &mut bool,
    show_help: &mut bool,
    auto_approve: &mut bool,
    focus: &mut Focus,
    mode: &mut Mode,
    state: &mut SessionState,
    context_files: &mut Vec<ContextFile>,
    chat_input: &mut String,
    term_input: &mut String,
) {
    let cmd = input.trim().to_lowercase();
    match cmd.as_str() {
        "help" => *show_help = !*show_help,
        "focus chat" => *focus = Focus::Chat,
        "focus term" | "focus terminal" => *focus = Focus::Terminal,
        "auto on" => *auto_approve = true,
        "auto off" => *auto_approve = false,
        "mode chat" => *mode = Mode::Chat,
        "mode agent" => *mode = Mode::Agent,
        "save session" => {
            if let Ok(path) = session::export_path() {
                if session::save_to(&path, state).is_ok() {
                    state.messages.push(Message {
                        role: Role::Assistant,
                        content: format!("Saved session to {}", path.display()),
                    });
                }
            }
        }
        "clear session" => {
            state.messages.clear();
            state.session_id = None;
            let _ = session::save_last(state);
        }
        "clear context" => {
            context_files.clear();
        }
        _ => {}
    }
    *show_palette = false;
    chat_input.clear();
    term_input.clear();
}

fn is_safe_command(cmd: &str, allowlist: &[String]) -> bool {
    let trimmed = cmd.trim();
    allowlist.iter().any(|prefix| trimmed.starts_with(prefix))
}
