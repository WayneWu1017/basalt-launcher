//! Test helper: starts fake_basalt through the Supervisor and then sleeps forever, so a test can
//! kill this process the hard way and check that fake_basalt and its child go with it.
//! usage: supervisor_probe <fake_basalt.exe> <port> <log_dir> <child_pid_file>
use std::time::Duration;

use basalt_launcher::command::LaunchSpec;
use basalt_launcher::process::Supervisor;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (exe, port, log_dir, pid_file) = (&a[1], &a[2], &a[3], &a[4]);
    let sup = Supervisor::new(log_dir.into());
    let spec = LaunchSpec {
        program: exe.into(),
        args: ["serve", "--host", "127.0.0.1", "--port", port.as_str()].iter().map(Into::into).collect(),
        env: vec![
            ("FAKE_MODE".into(), "grandchild".into()),
            ("FAKE_CHILD_PID_FILE".into(), pid_file.clone()),
        ],
        cwd: std::env::temp_dir(),
    };
    sup.start(spec, format!("http://127.0.0.1:{port}"), Duration::from_secs(60)).expect("start");
    loop {
        std::thread::sleep(Duration::from_secs(1));
    }
}
