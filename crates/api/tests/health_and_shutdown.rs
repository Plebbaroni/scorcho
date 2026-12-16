use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::Value;

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[test]
fn health_ok_then_sigterm_exits_cleanly_with_json_logs() -> TestResult {
    let mut child = Command::new(env!("CARGO_BIN_EXE_scorcho-api"))
        .env("SCORCHO_BIND", "127.0.0.1:0")
        .env("SCORCHO_LOG_FORMAT", "json")
        .env("RUST_LOG", "info")
        .stdout(Stdio::piped())
        .spawn()?;
    let mut lines = BufReader::new(child.stdout.take().ok_or("no stdout")?).lines();

    let port = loop {
        let line = lines.next().ok_or("exited before listening")??;
        let event: Value = serde_json::from_str(&line)?;
        if event["fields"]["message"] == "listening" {
            let addr = event["fields"]["addr"].as_str().ok_or("no addr")?;
            break addr.rsplit(':').next().ok_or("bad addr")?.parse::<u16>()?;
        }
    };

    let mut stream = TcpStream::connect(("127.0.0.1", port))?;
    stream.write_all(b"GET /health HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")?;
    let mut response = String::new();
    stream.read_to_string(&mut response)?;
    let (head, body) = response.split_once("\r\n\r\n").ok_or("no body")?;
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert_eq!(body, r#"{"status":"ok"}"#);

    let pid = child.id().to_string();
    assert!(
        Command::new("kill")
            .args(["-TERM", &pid])
            .status()?
            .success()
    );

    let deadline = Instant::now() + Duration::from_secs(5);
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if Instant::now() > deadline {
            child.kill()?;
            return Err("did not exit within 5s of SIGTERM".into());
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    assert!(status.success(), "{status}");

    let mut completed = false;
    for line in lines {
        let event: Value = serde_json::from_str(&line?)?;
        completed |= event["fields"]["message"] == "shutdown complete";
    }
    assert!(completed, "no `shutdown complete` log line");
    Ok(())
}
