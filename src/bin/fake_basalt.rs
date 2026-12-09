//! A stand-in for basalt.exe used by the supervisor tests. It never loads a model.
//!
//! Accepts `serve --config X --host H --port P [--allowed-host N] [--api-key-file F]`.
//! FAKE_MODE: ok (default) | exit_immediately | never_ready | grandchild | sleep.
//! It prints its pid and its full argument list first, so a test can find the process in the log
//! and can prove that a secret never reached the command line.
use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::Duration;

const HEALTH: &str = include_str!("../../tests/fixtures/health.json");
const MODELS: &str = include_str!("../../tests/fixtures/models.json");

fn sleep_forever() -> ! {
    loop {
        std::thread::sleep(Duration::from_secs(1));
    }
}

fn flag(args: &[String], name: &str) -> Option<String> {
    args.windows(2).find(|w| w[0] == name).map(|w| w[1].clone())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mode = std::env::var("FAKE_MODE").unwrap_or_else(|_| "ok".to_string());
    if mode == "sleep" {
        sleep_forever();
    }
    println!("pid {}", std::process::id());
    println!("args {}", args.join(" "));
    match mode.as_str() {
        "exit_immediately" => {
            println!("starting up");
            eprintln!("fatal: boom");
            std::process::exit(3);
        }
        "never_ready" => {
            println!("never ready: not listening");
            sleep_forever();
        }
        _ => {}
    }
    if mode == "grandchild" {
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .env("FAKE_MODE", "sleep")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("spawn grandchild");
        if let Ok(path) = std::env::var("FAKE_CHILD_PID_FILE") {
            std::fs::write(path, child.id().to_string()).unwrap();
        }
    }
    let host = flag(&args, "--host").unwrap_or_else(|| "127.0.0.1".to_string());
    let port: u16 = flag(&args, "--port").and_then(|p| p.parse().ok()).expect("--port");
    let listener = TcpListener::bind((host.as_str(), port)).expect("bind");
    println!("listening on {host}:{port}");
    for stream in listener.incoming() {
        let Ok(mut stream) = stream else { continue };
        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
        let mut request = Vec::new();
        let mut buf = [0u8; 1024];
        while !request.windows(4).any(|w| w == b"\r\n\r\n") {
            match stream.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => request.extend_from_slice(&buf[..n]),
            }
        }
        let first = String::from_utf8_lossy(&request);
        let path = first.split_whitespace().nth(1).unwrap_or("");
        let (status, body) = match path {
            "/health" => ("200 OK", HEALTH),
            "/v1/models" => ("200 OK", MODELS),
            _ => ("404 Not Found", "{}"),
        };
        let _ = write!(
            stream,
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
    }
}
