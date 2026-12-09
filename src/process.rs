//! Runs basalt.exe inside a Windows Job Object so that closing or killing the launcher takes
//! basalt.exe and everything it started with it (the engine child processes included).
use std::collections::VecDeque;
use std::ffi::c_void;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde::Serialize;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};

use crate::command::LaunchSpec;
use crate::health;
use crate::i18n::pick;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const RING_LINES: usize = 20;
const POLL: Duration = Duration::from_millis(500);

#[derive(Serialize, Clone, Debug, PartialEq)]
pub enum RunState {
    Stopped,
    Starting,
    Ready,
    Failed { exit_code: Option<i32>, last_lines: Vec<String> },
}

/// The pipes of basalt.exe stay open while any process it started is alive, so a reader cannot wait
/// for end-of-file. After the process exits we give the readers this long to deliver the last lines.
const FLUSH_GRACE: Duration = Duration::from_millis(250);

/// True when the output looks like Basalt failing to bind its address. Basalt prints
/// `port N is in use` for every bind failure, including an address that is not on this PC
/// (docs/spikes.md, S5/S6), so the caller should check the address itself before trusting it.
pub fn looks_like_bind_failure(lines: &[String]) -> bool {
    lines.iter().any(|l| l.contains("port") && l.contains("is in use"))
}

struct Job(HANDLE);
// A job handle is just a kernel object handle; it may be used and closed from any thread.
unsafe impl Send for Job {}

impl Job {
    fn new() -> Result<Job, String> {
        unsafe {
            let handle = CreateJobObjectW(None, PCWSTR::null()).map_err(|e| {
                format!(
                    "{}{e}",
                    pick("無法建立 Job Object：", "Cannot create the Job Object: ")
                )
            })?;
            let job = Job(handle);
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(
                job.0,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const c_void,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
            .map_err(|e| {
                format!(
                    "{}{e}",
                    pick("無法設定 Job Object：", "Cannot configure the Job Object: ")
                )
            })?;
            Ok(job)
        }
    }

    fn assign(&self, child: &Child) -> Result<(), String> {
        unsafe {
            AssignProcessToJobObject(self.0, HANDLE(child.as_raw_handle())).map_err(|e| {
                format!(
                    "{}{e}",
                    pick(
                        "無法把行程放進 Job Object：",
                        "Cannot assign the process to the Job Object: "
                    )
                )
            })
        }
    }

    fn terminate(&self) {
        unsafe {
            let _ = TerminateJobObject(self.0, 1);
        }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        // KILL_ON_JOB_CLOSE: closing the last handle ends every process still in the job.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

struct Active {
    job: Job,
    child: Child,
}

struct Shared {
    state: RunState,
    active: Option<Active>,
    /// Bumped by every start and stop; a monitor thread of an older generation stops itself.
    generation: u64,
}

type Ring = Arc<Mutex<VecDeque<String>>>;

#[derive(Clone)]
pub struct Supervisor {
    log_dir: PathBuf,
    shared: Arc<Mutex<Shared>>,
}

impl Supervisor {
    pub fn new(log_dir: PathBuf) -> Self {
        Supervisor {
            log_dir,
            shared: Arc::new(Mutex::new(Shared {
                state: RunState::Stopped,
                active: None,
                generation: 0,
            })),
        }
    }

    pub fn state(&self) -> RunState {
        self.shared.lock().unwrap().state.clone()
    }

    pub fn start(
        &self,
        spec: LaunchSpec,
        base_url: String,
        ready_timeout: Duration,
    ) -> Result<(), String> {
        let mut g = self.shared.lock().unwrap();
        if matches!(g.state, RunState::Starting | RunState::Ready) {
            return Err(pick("Basalt 已經在執行中", "Basalt is already running"));
        }
        fs::create_dir_all(&self.log_dir).map_err(|e| {
            format!(
                "{}{}",
                pick(
                    &format!("無法建立 log 資料夾 {}：", self.log_dir.display()),
                    &format!("Cannot create the log folder {}: ", self.log_dir.display())
                ),
                e
            )
        })?;
        let log_path = self.log_dir.join("basalt.log");
        let prev_path = self.log_dir.join("basalt.prev.log");
        if log_path.exists() {
            let _ = fs::remove_file(&prev_path);
            let _ = fs::rename(&log_path, &prev_path);
        }
        let log = Arc::new(Mutex::new(File::create(&log_path).map_err(|e| {
            format!(
                "{}{e}",
                pick(
                    &format!("無法建立 {}：", log_path.display()),
                    &format!("Cannot create {}: ", log_path.display())
                )
            )
        })?));

        let job = Job::new()?;
        let mut child = Command::new(&spec.program)
            .args(&spec.args)
            .envs(spec.env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
            .current_dir(&spec.cwd)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| {
                format!(
                    "{}{e}",
                    pick(
                        &format!("無法啟動 {}：", spec.program.display()),
                        &format!("Cannot start {}: ", spec.program.display())
                    )
                )
            })?;
        // There is a tiny window between spawn and assignment in which the child could start a
        // process of its own that escapes the job; basalt.exe loads its engine much later than that.
        if let Err(e) = job.assign(&child) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(e);
        }

        let ring: Ring = Arc::new(Mutex::new(VecDeque::new()));
        if let Some(out) = child.stdout.take() {
            pump(out, ring.clone(), log.clone());
        }
        if let Some(err) = child.stderr.take() {
            pump(err, ring.clone(), log.clone());
        }

        g.generation += 1;
        let generation = g.generation;
        g.state = RunState::Starting;
        g.active = Some(Active { job, child });
        drop(g);

        let shared = self.shared.clone();
        thread::spawn(move || monitor(shared, generation, ring, base_url, ready_timeout));
        Ok(())
    }

    /// Ends basalt.exe and every process it started. Safe to call in any state.
    pub fn stop(&self) {
        let active = {
            let mut g = self.shared.lock().unwrap();
            g.generation += 1;
            g.state = RunState::Stopped;
            g.active.take()
        };
        if let Some(mut a) = active {
            a.job.terminate();
            // Normally the child is gone at once. If it is not (the job could not end it), do not
            // freeze the caller: after a short wait end the direct child by hand.
            let deadline = Instant::now() + Duration::from_secs(3);
            while Instant::now() < deadline {
                if matches!(a.child.try_wait(), Ok(Some(_))) {
                    return;
                }
                thread::sleep(Duration::from_millis(50));
            }
            let _ = a.child.kill();
            let _ = a.child.wait();
        }
    }
}

impl Drop for Active {
    fn drop(&mut self) {
        self.job.terminate();
    }
}

fn pump<R: Read + Send + 'static>(source: R, ring: Ring, log: Arc<Mutex<File>>) {
    thread::spawn(move || {
        let mut reader = BufReader::new(source);
        let mut buf = Vec::new();
        loop {
            buf.clear();
            match reader.read_until(b'\n', &mut buf) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    // Lossy on purpose: a line that is not valid UTF-8 must not stop us reading,
                    // or the pipe fills up and basalt.exe blocks on its own output.
                    let line = String::from_utf8_lossy(&buf)
                        .trim_end_matches(['\r', '\n'])
                        .to_string();
                    if let Ok(mut f) = log.lock() {
                        let _ = writeln!(f, "{line}");
                        let _ = f.flush();
                    }
                    let mut r = ring.lock().unwrap();
                    if r.len() == RING_LINES {
                        r.pop_front();
                    }
                    r.push_back(line);
                }
            }
        }
    });
}

fn snapshot(ring: &Ring) -> Vec<String> {
    ring.lock().unwrap().iter().cloned().collect()
}

fn monitor(
    shared: Arc<Mutex<Shared>>,
    generation: u64,
    ring: Ring,
    base_url: String,
    ready_timeout: Duration,
) {
    let started = Instant::now();
    loop {
        thread::sleep(POLL);
        let was_starting;
        {
            let mut g = shared.lock().unwrap();
            if g.generation != generation {
                return;
            }
            let Some(active) = g.active.as_mut() else { return };
            if let Ok(Some(status)) = active.child.try_wait() {
                drop(g);
                thread::sleep(FLUSH_GRACE);
                let mut g = shared.lock().unwrap();
                if g.generation != generation {
                    return;
                }
                g.state = RunState::Failed {
                    exit_code: status.code(),
                    last_lines: snapshot(&ring),
                };
                // basalt.exe is gone; take down anything it left running.
                g.active = None;
                return;
            }
            was_starting = g.state == RunState::Starting;
        }
        if !was_starting {
            continue;
        }
        // Not holding the lock: this can take up to a couple of seconds.
        let ready = health::is_ready(&base_url);
        let mut g = shared.lock().unwrap();
        if g.generation != generation {
            return;
        }
        if ready {
            g.state = RunState::Ready;
        } else if started.elapsed() > ready_timeout {
            let mut lines = snapshot(&ring);
            lines.push(pick(
                &format!(
                    "啟動器：等了 {} 秒 Basalt 仍未就緒，已結束它。",
                    ready_timeout.as_secs()
                ),
                &format!(
                    "Launcher: Basalt did not become ready after {} seconds, so it was stopped.",
                    ready_timeout.as_secs()
                ),
            ));
            if lines.len() > RING_LINES {
                lines.remove(0);
            }
            g.state = RunState::Failed { exit_code: None, last_lines: lines };
            g.active = None; // dropping it terminates the job
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    use crate::command::LaunchSpec;
    use crate::i18n::{self, Lang};

    fn unique_temp_dir(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "basalt-launcher-process-{}-{}-{}",
            name,
            std::process::id(),
            nanos
        ));
        dir
    }

    fn spec_for(program: PathBuf, cwd: PathBuf) -> LaunchSpec {
        LaunchSpec {
            program,
            args: vec![OsString::from("serve")],
            env: Vec::new(),
            cwd,
        }
    }

    #[test]
    fn start_while_running_is_rejected_in_english() {
        // 用 cmd.exe 當被啟動的程式，跑個 30 秒的 sleep，讓狀態停在 Starting。
        let log_dir = unique_temp_dir("start_while_running");
        let supervisor = super::Supervisor::new(log_dir.clone());
        let program = PathBuf::from(r"C:\Windows\System32\cmd.exe");
        let cwd = PathBuf::from(r"C:\Windows\System32");
        let base = "http://127.0.0.1:1"; // 一定連不上，狀態不會變成 Ready。
        supervisor
            .start(spec_for(program.clone(), cwd.clone()), base.to_string(), std::time::Duration::from_secs(60))
            .expect("第一次啟動應成功");
        let err = i18n::with_lang(Lang::En, || {
            supervisor
                .start(
                    spec_for(program, cwd),
                    base.to_string(),
                    std::time::Duration::from_secs(60),
                )
                .unwrap_err()
        });
        assert!(!i18n::has_cjk(&err), "英文錯誤含中文：{}", err);
        assert!(err.contains("already"), "應含 already：{}", err);
        supervisor.stop();
        let _ = std::fs::remove_dir_all(&log_dir);
    }

    #[test]
    fn start_with_an_unusable_program_and_log_dir_reports_english_errors() {
        let supervisor = super::Supervisor::new(PathBuf::from("/"));
        let spec = spec_for(
            PathBuf::from(r"C:\Windows\definitely-not-here\basalt.exe"),
            PathBuf::from(r"C:\Windows\System32"),
        );
        let err = i18n::with_lang(Lang::En, || {
            supervisor
                .start(spec, "http://127.0.0.1:1".to_string(), std::time::Duration::from_secs(1))
                .unwrap_err()
        });
        assert!(!i18n::has_cjk(&err), "英文錯誤含中文：{}", err);
        assert!(err.contains("start"), "應含 start：{}", err);

        // log 資料夾建不起來（"/" 不是 Windows 有效路徑）：錯誤訊息也應是英文。
        let dir = unique_temp_dir("bad_log_dir");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("file"), b"x").unwrap();
        let supervisor = super::Supervisor::new(dir.join("file").join("logs"));
        let spec = spec_for(
            PathBuf::from(r"C:\Windows\System32\cmd.exe"),
            PathBuf::from(r"C:\Windows\System32"),
        );
        let err = i18n::with_lang(Lang::En, || {
            supervisor
                .start(spec, "http://127.0.0.1:1".to_string(), std::time::Duration::from_secs(1))
                .unwrap_err()
        });
        supervisor.stop();
        assert!(!i18n::has_cjk(&err), "英文錯誤含中文：{}", err);
        assert!(err.contains("log folder"), "應含 log folder：{}", err);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
