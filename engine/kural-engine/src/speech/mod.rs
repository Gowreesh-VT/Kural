//! Talks to a helper process, which runs the models (PRD 11.2, 11.9 H). One JSON message a
//! line. The messages hold what people said, so nothing here may log them.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::thread;
use std::time::Duration;

use serde_json::Value;

/// Loading Flex took 10 to 16 seconds in tests, so the PRD's 20 leaves too little room.
const START: Duration = Duration::from_secs(60);

/// On Windows, a helper would open a black window, and take as much of the processor as the call.
pub fn hide_window(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x4000;
        command.creation_flags(CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS);
    }
    #[cfg(not(windows))]
    let _ = command;
}

#[derive(Debug, PartialEq)]
pub enum Trouble {
    /// The helper couldn't start, stopped, or didn't answer. It is started again next time.
    Broken,
    /// The helper is fine, but refused this request. A fixed code, such as "no_speech".
    Refused(String),
}

pub struct Helper {
    program: String,
    arguments: Vec<String>,
    running: Option<Running>,
}

struct Running {
    child: Child,
    input: ChildStdin,
    replies: Receiver<Value>,
    engine: String,
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Helper {
    pub fn new(program: String, arguments: Vec<String>) -> Self {
        Self {
            program,
            arguments,
            running: None,
        }
    }

    fn start(&self) -> Option<Running> {
        // The call comes first: helpers give way to everything else (TRN-9).
        let mut command = if cfg!(unix) {
            let mut nice = Command::new("nice");
            nice.args(["-n", "10", &self.program]);
            nice
        } else {
            Command::new(&self.program)
        };
        hide_window(&mut command);
        let mut child = command
            .args(&self.arguments)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let input = child.stdin.take()?;
        let output = child.stdout.take()?;
        let (tx, replies) = channel();
        thread::spawn(move || {
            for line in BufReader::new(output).lines() {
                let Ok(line) = line else { return };
                if let Ok(reply) = serde_json::from_str(&line)
                    && tx.send(reply).is_err()
                {
                    return;
                }
            }
        });
        let mut running = Running {
            child,
            input,
            replies,
            engine: String::new(),
        };
        let hello = recv_awake(&running.replies, START).ok()?;
        if hello["ready"] != true {
            return None;
        }
        running.engine = hello["engine"].as_str()?.to_owned();
        Some(running)
    }

    fn running(&mut self) -> Result<&mut Running, Trouble> {
        if self.running.is_none() {
            self.running = self.start();
        }
        self.running.as_mut().ok_or(Trouble::Broken)
    }

    /// The model's name and version.
    pub fn engine(&mut self) -> Result<String, Trouble> {
        self.running().map(|r| r.engine.clone())
    }

    pub fn ask(&mut self, request: &Value, timeout: Duration) -> Result<Value, Trouble> {
        let result = self.running().and_then(|r| exchange(r, request, timeout));
        if result == Err(Trouble::Broken) {
            self.running = None;
        }
        result
    }

    /// Frees the model's memory.
    pub fn stop(&mut self) {
        self.running = None;
    }
}

fn exchange(running: &mut Running, request: &Value, timeout: Duration) -> Result<Value, Trouble> {
    writeln!(running.input, "{request}").map_err(|_| Trouble::Broken)?;
    running.input.flush().map_err(|_| Trouble::Broken)?;
    let reply = recv_awake(&running.replies, timeout).map_err(|_| Trouble::Broken)?;
    if reply["id"] != request["id"] {
        return Err(Trouble::Broken);
    }
    if reply["ok"] == true {
        Ok(reply)
    } else {
        let code = reply["error"].as_str().unwrap_or("unknown");
        Err(Trouble::Refused(code.to_owned()))
    }
}

/// Waits for a reply. Counts short waits instead of looking at a clock, so waking from sleep
/// doesn't look like a stalled helper.
fn recv_awake(replies: &Receiver<Value>, timeout: Duration) -> Result<Value, RecvTimeoutError> {
    let mut left = timeout;
    loop {
        let wait = left.min(Duration::from_secs(1));
        match replies.recv_timeout(wait) {
            Err(RecvTimeoutError::Timeout) if left > wait => left -= wait,
            other => return other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn recv_awake_delivers_replies_and_times_out() {
        let (tx, rx) = channel();
        tx.send(json!({"ok": true})).unwrap();
        assert_eq!(
            recv_awake(&rx, Duration::from_secs(2)).unwrap(),
            json!({"ok": true})
        );
        assert_eq!(
            recv_awake(&rx, Duration::from_millis(50)),
            Err(RecvTimeoutError::Timeout)
        );
    }
}
