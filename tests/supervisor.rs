use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use basalt_launcher::command::LaunchSpec;
use basalt_launcher::portcheck::parse_tasklist_csv;
use basalt_launcher::process::{looks_like_bind_failure, RunState, Supervisor};

const FAKE: &str = env!("CARGO_BIN_EXE_fake_basalt");
const PROBE: &str = env!("CARGO_BIN_EXE_supervisor_probe");

fn temp_dir(name: &str) -> PathBuf {
    let n = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("bl-sup-{name}-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn free_port() -> u16 {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    l.local_addr().unwrap().port()
}

fn base(port: u16) -> String {
    format!("http://127.0.0.1:{port}")
}

fn spec(program: &str, cwd: &Path, port: u16, mode: &str, extra_env: &[(&str, String)], extra_args: &[&str]) -> LaunchSpec {
    let mut args: Vec<OsString> = ["serve", "--host", "127.0.0.1", "--port"].iter().map(Into::into).collect();
    args.push(port.to_string().into());
    args.extend(extra_args.iter().map(OsString::from));
    let mut env = vec![("FAKE_MODE".to_string(), mode.to_string())];
    env.extend(extra_env.iter().map(|(k, v)| (k.to_string(), v.clone())));
    LaunchSpec { program: program.into(), args, env, cwd: cwd.to_path_buf() }
}

fn wait_until(what: &str, secs: u64, mut cond: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < end {
        if cond() {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    panic!("timed out waiting for: {what}");
}

fn pid_alive(pid: u32) -> bool {
    let out = Command::new("tasklist")
        .args(["/FI", &format!("PID eq {pid}"), "/FO", "CSV", "/NH"])
        .output()
        .unwrap();
    parse_tasklist_csv(&String::from_utf8_lossy(&out.stdout), pid).is_some()
}

/// fake_basalt prints `pid N` first; the supervisor copies its output into basalt.log.
fn fake_pid(log_dir: &Path) -> u32 {
    let mut pid = None;
    wait_until("pid line in basalt.log", 10, || {
        let text = std::fs::read_to_string(log_dir.join("basalt.log")).unwrap_or_default();
        pid = text.lines().find_map(|l| l.strip_prefix("pid ")).and_then(|p| p.trim().parse().ok());
        pid.is_some()
    });
    pid.unwrap()
}

fn read_pid_file(path: &Path) -> u32 {
    let mut pid = None;
    wait_until("child pid file", 10, || {
        pid = std::fs::read_to_string(path).ok().and_then(|t| t.trim().parse().ok());
        pid.is_some()
    });
    pid.unwrap()
}

fn wait_dead(what: &str, pid: u32) {
    wait_until(&format!("{what} (pid {pid}) to be gone"), 8, || !pid_alive(pid));
}

fn wait_state(sup: &Supervisor, what: &str, secs: u64, pred: impl Fn(&RunState) -> bool) {
    wait_until(what, secs, || pred(&sup.state()));
}

#[test]
fn ok_becomes_ready_and_stop_kills_it() {
    let (dir, port) = (temp_dir("ok"), free_port());
    let sup = Supervisor::new(dir.join("logs"));
    sup.start(spec(FAKE, &dir, port, "ok", &[], &[]), base(port), Duration::from_secs(20)).unwrap();
    wait_state(&sup, "Ready", 15, |s| *s == RunState::Ready);
    let pid = fake_pid(&dir.join("logs"));
    assert!(pid_alive(pid));
    sup.stop();
    assert_eq!(sup.state(), RunState::Stopped);
    wait_dead("fake_basalt", pid);
}

#[test]
fn exit_immediately_becomes_failed_with_code_and_last_lines() {
    let (dir, port) = (temp_dir("exit"), free_port());
    let sup = Supervisor::new(dir.join("logs"));
    sup.start(spec(FAKE, &dir, port, "exit_immediately", &[], &[]), base(port), Duration::from_secs(20)).unwrap();
    wait_state(&sup, "Failed", 10, |s| matches!(s, RunState::Failed { .. }));
    match sup.state() {
        RunState::Failed { exit_code, last_lines } => {
            assert_eq!(exit_code, Some(3));
            assert!(last_lines.iter().any(|l| l == "starting up"), "{last_lines:?}");
            assert!(last_lines.iter().any(|l| l == "fatal: boom"), "{last_lines:?}");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn never_ready_times_out_to_failed_and_leaves_no_process() {
    let (dir, port) = (temp_dir("never"), free_port());
    let sup = Supervisor::new(dir.join("logs"));
    sup.start(spec(FAKE, &dir, port, "never_ready", &[], &[]), base(port), Duration::from_secs(2)).unwrap();
    let pid = fake_pid(&dir.join("logs"));
    wait_state(&sup, "Failed", 15, |s| matches!(s, RunState::Failed { .. }));
    match sup.state() {
        RunState::Failed { exit_code, last_lines } => {
            assert_eq!(exit_code, None);
            assert!(last_lines.last().unwrap().contains("未就緒"), "{last_lines:?}");
        }
        other => panic!("{other:?}"),
    }
    wait_dead("fake_basalt", pid);
}

#[test]
fn stop_while_starting_ends_in_stopped() {
    let (dir, port) = (temp_dir("stopstart"), free_port());
    let sup = Supervisor::new(dir.join("logs"));
    sup.start(spec(FAKE, &dir, port, "never_ready", &[], &[]), base(port), Duration::from_secs(60)).unwrap();
    assert_eq!(sup.state(), RunState::Starting);
    let pid = fake_pid(&dir.join("logs"));
    sup.stop();
    assert_eq!(sup.state(), RunState::Stopped);
    wait_dead("fake_basalt", pid);
    // The monitor thread of the stopped run must not flip the state afterwards.
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(sup.state(), RunState::Stopped);
}

#[test]
fn start_twice_is_an_error() {
    let (dir, port) = (temp_dir("twice"), free_port());
    let sup = Supervisor::new(dir.join("logs"));
    sup.start(spec(FAKE, &dir, port, "never_ready", &[], &[]), base(port), Duration::from_secs(60)).unwrap();
    assert!(sup.start(spec(FAKE, &dir, port, "never_ready", &[], &[]), base(port), Duration::from_secs(60)).is_err());
    sup.stop();
    // After a stop it can be started again.
    sup.start(spec(FAKE, &dir, port, "ok", &[], &[]), base(port), Duration::from_secs(20)).unwrap();
    wait_state(&sup, "Ready", 15, |s| *s == RunState::Ready);
    sup.stop();
}

#[test]
fn stop_kills_the_grandchild() {
    let (dir, port) = (temp_dir("grand"), free_port());
    let pid_file = dir.join("child.pid");
    let sup = Supervisor::new(dir.join("logs"));
    sup.start(
        spec(FAKE, &dir, port, "grandchild", &[("FAKE_CHILD_PID_FILE", pid_file.display().to_string())], &[]),
        base(port),
        Duration::from_secs(20),
    )
    .unwrap();
    wait_state(&sup, "Ready", 15, |s| *s == RunState::Ready);
    let child = read_pid_file(&pid_file);
    assert!(pid_alive(child));
    sup.stop();
    wait_dead("grandchild", child);
}

#[test]
fn killing_the_launcher_kills_basalt_and_its_child() {
    let (dir, port) = (temp_dir("killl"), free_port());
    let (log_dir, pid_file) = (dir.join("logs"), dir.join("child.pid"));
    let mut probe = Command::new(PROBE)
        .args([FAKE, &port.to_string(), &log_dir.display().to_string(), &pid_file.display().to_string()])
        .spawn()
        .unwrap();
    wait_until("fake_basalt answering /health", 15, || basalt_launcher::health::is_ready(&base(port)));
    let (fake, child) = (fake_pid(&log_dir), read_pid_file(&pid_file));
    assert!(pid_alive(fake) && pid_alive(child));

    // The hard way: no destructors, no cleanup code of ours runs.
    let status = Command::new("taskkill").args(["/F", "/PID", &probe.id().to_string()]).status().unwrap();
    assert!(status.success());
    let _ = probe.wait();

    wait_dead("fake_basalt", fake);
    wait_dead("its child", child);
}

#[test]
fn works_when_the_directory_has_spaces_and_unicode() {
    let (dir, port) = (temp_dir("uni"), free_port());
    let home = dir.join("my 測試 dir");
    std::fs::create_dir_all(home.join("bin")).unwrap();
    let exe = home.join("bin").join("basalt.exe");
    std::fs::copy(FAKE, &exe).unwrap();
    let sup = Supervisor::new(dir.join("日誌 logs"));
    sup.start(spec(exe.to_str().unwrap(), &home, port, "ok", &[], &[]), base(port), Duration::from_secs(20)).unwrap();
    wait_state(&sup, "Ready", 15, |s| *s == RunState::Ready);
    sup.stop();
}

#[test]
fn log_is_rotated_and_never_contains_the_key() {
    let (dir, port) = (temp_dir("log"), free_port());
    let key_file = dir.join("api-key.txt");
    std::fs::write(&key_file, "SECRET-123\r\n").unwrap();
    let logs = dir.join("logs");
    let sup = Supervisor::new(logs.clone());
    let key_arg = key_file.display().to_string();
    for _ in 0..2 {
        sup.start(spec(FAKE, &dir, port, "ok", &[], &["--api-key-file", &key_arg]), base(port), Duration::from_secs(20)).unwrap();
        wait_state(&sup, "Ready", 15, |s| *s == RunState::Ready);
        sup.stop();
    }
    let current = std::fs::read_to_string(logs.join("basalt.log")).unwrap();
    let previous = std::fs::read_to_string(logs.join("basalt.prev.log")).expect("basalt.prev.log after the second start");
    // The fake prints its whole command line, so the file path is in the log but the key is not.
    assert!(current.contains("--api-key-file"), "{current}");
    assert!(!current.contains("SECRET-123") && !previous.contains("SECRET-123"));
}

#[test]
fn recognises_the_recorded_bind_error() {
    // Real output recorded in docs/spikes.md (S5/S6).
    let lines = vec![
        "[server] legend   pp=prompt read  tg=generation".to_string(),
        "[server] error: port 18081 is in use (--port N)".to_string(),
    ];
    assert!(looks_like_bind_failure(&lines));
    assert!(!looks_like_bind_failure(&["[server] ready    http://127.0.0.1:8080/v1".to_string()]));
    assert!(!looks_like_bind_failure(&[]));
}
