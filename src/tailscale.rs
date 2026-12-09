use std::net::Ipv4Addr;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Serialize;

/// CREATE_NO_WINDOW：執行 tailscale 時不閃出主控台視窗。
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// `tailscale status --json` 的固定安裝路徑（PATH 上找不到時再試這個）。
const PROGRAM_FILES: &str = r"C:\Program Files\Tailscale\tailscale.exe";

/// Running 時從 status JSON 抓到的資訊。
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct TailscaleInfo {
    pub ipv4: String,
    /// MagicDNS 名稱，不含結尾的點。
    pub dns_name: String,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub enum TailscaleState {
    NotInstalled,
    /// 參數是 BackendState（例如 "NeedsLogin"、"Stopped"）或原因。
    NotRunning(String),
    Running(TailscaleInfo),
}

/// 解析 `tailscale status --json` 的輸出。輸入不合法的 JSON 回 `NotRunning("unreadable")`；
/// 所有欄位都用防禦性讀法，缺欄位、型別不對都不 panic。
pub fn parse_status(json: &str) -> TailscaleState {
    let value: serde_json::Value = match serde_json::from_str(json) {
        Ok(v) => v,
        Err(_) => return TailscaleState::NotRunning("unreadable".to_string()),
    };

    let backend_state = value
        .get("BackendState")
        .and_then(|v| v.as_str())
        .unwrap_or("unreadable");
    if backend_state != "Running" {
        return TailscaleState::NotRunning(backend_state.to_string());
    }

    let self_obj = value.get("Self");
    let ips = self_obj
        .and_then(|s| s.get("TailscaleIPs"))
        .and_then(|v| v.as_array());
    // TailscaleIPs 先列 IPv4 再列 IPv6，取第一個能 parse 成 Ipv4Addr 的。
    let ipv4 = ips.and_then(|list| {
        list.iter()
            .filter_map(|v| v.as_str())
            .find_map(|s| s.parse::<Ipv4Addr>().ok())
    });
    let ipv4 = match ipv4 {
        Some(ip) => ip.to_string(),
        // Running 但沒有可用的 IPv4：無法當連線位址，當 NotRunning 處理。
        None => return TailscaleState::NotRunning("no-ipv4".to_string()),
    };

    let dns_name = self_obj
        .and_then(|s| s.get("DNSName"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim_end_matches('.')
        .to_string();

    TailscaleState::Running(TailscaleInfo { ipv4, dns_name })
}

/// 偵測這台機器的 Tailscale 狀態。先試 PATH 上的 `tailscale`，
/// 再試 `C:\Program Files\Tailscale\tailscale.exe`；都不能執行回 `NotInstalled`。
/// 任何失敗都不 panic、不阻塞呼叫端。
pub fn detect() -> TailscaleState {
    for exe in [PathBuf::from("tailscale"), PathBuf::from(PROGRAM_FILES)] {
        if let Some(state) = run_status(&exe) {
            return state;
        }
    }
    TailscaleState::NotInstalled
}

/// 跑 `tailscale status --json` 並解析。只有「指令根本無法執行」才回 None（讓呼叫端換下一個候選）；
/// 指令跑了但失敗（例如 Tailscale 服務沒啟動）表示已安裝，要回 `NotRunning`，不能當成沒安裝。
fn run_status(exe: &Path) -> Option<TailscaleState> {
    let output = Command::new(exe)
        .arg("status")
        .arg("--json")
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    Some(state_from_output(
        output.status.success(),
        &String::from_utf8_lossy(&output.stdout),
    ))
}

/// 把「指令跑完了」的結果轉成狀態。失敗但仍印出 JSON 時照 JSON 解讀（例如 `Stopped`）；
/// 失敗又沒有可讀的 JSON 就是 `NotRunning("error")`。
pub fn state_from_output(success: bool, stdout: &str) -> TailscaleState {
    if success || stdout.trim_start().starts_with('{') {
        parse_status(stdout)
    } else {
        TailscaleState::NotRunning("error".to_string())
    }
}

#[cfg(test)]
mod tests {
    // fixture 取自 `tailscale status --json` 的結構（只留我們用到的欄位）。
    const RUNNING: &str = r#"{
        "BackendState": "Running",
        "Self": {
            "DNSName": "host.tail1234.ts.net.",
            "TailscaleIPs": ["100.101.102.103", "fd7a:115c:a1e0::1234"]
        }
    }"#;

    #[test]
    fn running_status_gives_ip_and_name() {
        let state = super::parse_status(RUNNING);
        assert_eq!(
            state,
            super::TailscaleState::Running(super::TailscaleInfo {
                ipv4: "100.101.102.103".to_string(),
                dns_name: "host.tail1234.ts.net".to_string(),
            })
        );
    }

    #[test]
    fn needs_login_is_not_running() {
        let json = RUNNING.replace("\"Running\"", "\"NeedsLogin\"");
        match super::parse_status(&json) {
            super::TailscaleState::NotRunning(state) => assert_eq!(state, "NeedsLogin"),
            other => panic!("應為 NotRunning，實際：{:?}", other),
        }
    }

    #[test]
    fn stopped_is_not_running() {
        let json = RUNNING.replace("\"Running\"", "\"Stopped\"");
        match super::parse_status(&json) {
            super::TailscaleState::NotRunning(state) => assert_eq!(state, "Stopped"),
            other => panic!("應為 NotRunning，實際：{:?}", other),
        }
    }

    #[test]
    fn running_without_an_ipv4_is_not_running() {
        let json = r#"{
            "BackendState": "Running",
            "Self": {
                "DNSName": "host.tail1234.ts.net.",
                "TailscaleIPs": ["fd7a:115c:a1e0::1234"]
            }
        }"#;
        assert!(matches!(
            super::parse_status(json),
            super::TailscaleState::NotRunning(_)
        ));
    }

    #[test]
    fn garbage_is_not_running() {
        assert_eq!(
            super::parse_status("this is not json {{{"),
            super::TailscaleState::NotRunning("unreadable".to_string())
        );
    }

    #[test]
    fn dns_name_without_a_trailing_dot_is_kept() {
        let json = RUNNING.replace("host.tail1234.ts.net.", "host.tail1234.ts.net");
        match super::parse_status(&json) {
            super::TailscaleState::Running(info) => assert_eq!(info.dns_name, "host.tail1234.ts.net"),
            other => panic!("應為 Running，實際：{:?}", other),
        }
    }

    #[test]
    fn a_command_that_ran_but_failed_is_not_running_rather_than_missing() {
        // 服務沒啟動：指令存在、退出碼非 0、沒有 JSON。
        assert_eq!(
            super::state_from_output(false, ""),
            super::TailscaleState::NotRunning("error".to_string())
        );
        // 退出碼非 0 但仍印出 JSON：照 JSON 解讀。
        let stopped = RUNNING.replace("\"Running\"", "\"Stopped\"");
        assert_eq!(
            super::state_from_output(false, &stopped),
            super::TailscaleState::NotRunning("Stopped".to_string())
        );
        // 正常成功。
        assert!(matches!(
            super::state_from_output(true, RUNNING),
            super::TailscaleState::Running(_)
        ));
    }

    #[test]
    fn live_detect_does_not_panic() {
        // 這台機器上有沒有 Tailscale 都無所謂，只要求不 panic。
        let _ = super::detect();
    }
}