use anyhow::Result;
use portable_pty::{native_pty_system, CommandBuilder, PtySize};
use std::io::{Read, Write};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};
use vt100::Parser;

pub struct TerminalPane {
    writer: Box<dyn Write + Send>,
    rx: Receiver<String>,
    parser: Parser,
}

impl TerminalPane {
    pub fn new() -> Result<Self> {
        let pty_system = native_pty_system();
        let pair = pty_system.openpty(PtySize {
            rows: 24,
            cols: 80,
            pixel_width: 0,
            pixel_height: 0,
        })?;

        let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/bash".to_string());
        let cmd = CommandBuilder::new(shell);
        pair.slave.spawn_command(cmd)?;

        let mut reader = pair.master.try_clone_reader()?;
        let writer = pair.master.take_writer()?;
        let (tx, rx) = mpsc::channel::<String>();

        thread::spawn(move || {
            let mut buf = [0u8; 4096];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        let chunk = String::from_utf8_lossy(&buf[..n]).to_string();
                        let _ = tx.send(chunk);
                    }
                    Err(_) => break,
                }
            }
        });

        Ok(Self {
            writer,
            rx,
            parser: Parser::new(24, 80, 1000),
        })
    }

    pub fn write_line(&mut self, line: &str) -> Result<()> {
        self.writer.write_all(line.as_bytes())?;
        self.writer.write_all(b"\n")?;
        self.writer.flush()?;
        Ok(())
    }

    pub fn run_command_capture(&mut self, cmd: &str, timeout: Duration) -> Result<String> {
        let nonce = format!(
            "{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        );
        let start_marker = format!("__H2_ASSIST_START_{nonce}__");
        let end_marker = format!("__H2_ASSIST_END_{nonce}__");
        let full_cmd = format!(
            "printf '%s\\n' '{start}'; {cmd}; printf '%s\\n' '{end}'",
            start = start_marker,
            end = end_marker,
            cmd = cmd
        );
        self.write_line(&full_cmd)?;

        let start_time = Instant::now();
        loop {
            if start_time.elapsed() > timeout {
                return Ok("error: command timed out".to_string());
            }
            match self.rx.recv_timeout(Duration::from_millis(100)) {
                Ok(chunk) => {
                    self.parser.process(chunk.as_bytes());
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(_) => break,
            }
            if let Some(output) = extract_between_markers(&self.parser, &start_marker, &end_marker) {
                return Ok(output);
            }
        }
        Ok("error: marker output not found".to_string())
    }

    pub fn drain_output(&mut self) {
        while let Ok(chunk) = self.rx.try_recv() {
            self.parser.process(chunk.as_bytes());
        }
    }

    pub fn set_size(&mut self, rows: u16, cols: u16) {
        let rows = rows.max(1);
        let cols = cols.max(1);
        self.parser.set_size(rows, cols);
    }

    pub fn visible_lines(&self) -> Vec<String> {
        let screen = self.parser.screen();
        let rows = screen.size().0;
        let cols = screen.size().1;
        if rows == 0 || cols == 0 {
            return Vec::new();
        }
        screen.rows(0, cols).take(rows as usize).collect()
    }

    pub fn all_lines(&self) -> Vec<String> {
        let contents = self.parser.screen().contents();
        contents.lines().map(|line| line.to_string()).collect()
    }

    pub fn tail_lines(&self, count: usize) -> Vec<String> {
        let lines = self.visible_lines();
        if lines.len() <= count {
            return lines;
        }
        lines[lines.len() - count..].to_vec()
    }
}

fn extract_between_markers(parser: &Parser, start_marker: &str, end_marker: &str) -> Option<String> {
    let screen = parser.screen();
    let rows = screen.size().0;
    let cols = screen.size().1;
    if rows == 0 || cols == 0 {
        return None;
    }
    let lines: Vec<String> = screen.rows(0, cols).take(rows as usize).collect();
    let start_idx = lines.iter().position(|line| line.trim() == start_marker)?;
    let end_idx = lines
        .iter()
        .skip(start_idx + 1)
        .position(|line| line.trim() == end_marker)?;
    let end_pos = start_idx + 1 + end_idx;
    let output = lines[start_idx + 1..end_pos].join("\n");
    Some(output.trim().to_string())
}
