use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

const TIMEOUT: Duration = Duration::from_secs(5);

fn parse_log(line: &str) -> TestResult<Value> {
    serde_json::from_str(line).map_err(|err| format!("non-JSON log line {line:?}: {err}").into())
}

/// The running binary; killed on drop so a failed assertion never leaks it.
struct Server {
    child: Child,
    logs: Receiver<String>,
    port: u16,
}

impl Server {
    fn start() -> TestResult<Self> {
        let mut child = Command::new(env!("CARGO_BIN_EXE_scorcho-api"))
            .env("SCORCHO_BIND", "127.0.0.1:0")
            .env("SCORCHO_LOG_FORMAT", "json")
            .env("RUST_LOG", "info")
            .stdout(Stdio::piped())
            .spawn()?;
        let stdout = child.stdout.take().ok_or("no stdout")?;
        let (tx, logs) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        let mut server = Self {
            child,
            logs,
            port: 0,
        };
        let listening = server.wait_for("listening")?;
        let addr = listening["fields"]["addr"].as_str().ok_or("no addr")?;
        server.port = addr.rsplit(':').next().ok_or("bad addr")?.parse()?;
        Ok(server)
    }

    /// Reads log lines until one has `message`, failing on any non-JSON line.
    fn wait_for(&self, message: &str) -> TestResult<Value> {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            let line = match self.logs.recv_timeout(remaining) {
                Ok(line) => line,
                Err(RecvTimeoutError::Timeout) => return Err(format!("no `{message}` log").into()),
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(format!("exited before `{message}` log").into());
                }
            };
            let event = parse_log(&line)?;
            if event["fields"]["message"] == message {
                return Ok(event);
            }
        }
    }

    /// After exit: every remaining log message, failing on any non-JSON line.
    fn remaining_messages(&self) -> TestResult<Vec<String>> {
        let mut messages = Vec::new();
        loop {
            match self.logs.recv_timeout(TIMEOUT) {
                Ok(line) => {
                    let event = parse_log(&line)?;
                    let message = event["fields"]["message"].as_str().ok_or("no message")?;
                    messages.push(message.to_owned());
                }
                Err(RecvTimeoutError::Disconnected) => return Ok(messages),
                Err(RecvTimeoutError::Timeout) => return Err("stdout not closed after exit".into()),
            }
        }
    }

    fn connect(&self) -> TestResult<TcpStream> {
        let stream = TcpStream::connect(("127.0.0.1", self.port))?;
        stream.set_read_timeout(Some(TIMEOUT))?;
        Ok(stream)
    }

    fn terminate(&mut self) -> TestResult<(ExitStatus, Duration)> {
        let started = Instant::now();
        let pid = self.child.id().to_string();
        if !Command::new("kill")
            .args(["-TERM", &pid])
            .status()?
            .success()
        {
            return Err("kill -TERM failed".into());
        }
        loop {
            if let Some(status) = self.child.try_wait()? {
                return Ok((status, started.elapsed()));
            }
            if started.elapsed() > TIMEOUT {
                return Err("did not exit within 5 s of SIGTERM".into());
            }
            thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn health_ok_then_sigterm_exits_cleanly_with_json_logs() -> TestResult {
    let mut server = Server::start()?;

    let mut stream = server.connect()?;
    stream.write_all(b"GET /health HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")?;
    let mut response = String::new();
    stream.read_to_string(&mut response)?;
    let (head, body) = response.split_once("\r\n\r\n").ok_or("no body")?;
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert_eq!(body, r#"{"status":"ok"}"#);

    let (status, _) = server.terminate()?;
    assert!(status.success(), "{status}");
    let messages = server.remaining_messages()?;
    assert_eq!(
        messages.last().map(String::as_str),
        Some("shutdown complete"),
        "{messages:?}"
    );
    Ok(())
}

#[test]
fn unfinished_request_does_not_hold_shutdown_past_5_s() -> TestResult {
    let mut server = Server::start()?;

    let mut stream = server.connect()?;
    stream.write_all(b"GET /health HTTP/1.1\r\nHost: localhost\r\n")?;
    thread::sleep(Duration::from_millis(100));

    let (status, elapsed) = server.terminate()?;
    assert!(status.success(), "{status}");
    assert!(elapsed < TIMEOUT, "took {elapsed:?}");
    let messages = server.remaining_messages()?;
    assert!(
        messages
            .iter()
            .any(|m| m == "requests still open after grace period, exiting"),
        "{messages:?}"
    );
    assert_eq!(
        messages.last().map(String::as_str),
        Some("shutdown forced, open requests dropped"),
        "{messages:?}"
    );
    Ok(())
}
