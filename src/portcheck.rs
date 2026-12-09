use std::os::windows::process::CommandExt;
use std::process::Command;

/// CREATE_NO_WINDOW：執行外部指令時不閃出主控台視窗。
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// 占用某個埠的行程。
#[derive(Debug, Clone, PartialEq)]
pub struct PortOwner {
    pub pid: u32,
    pub name: String,
}

/// 一個接聽中的 TCP 位址：位址（不含埠與方括號）與行程 PID。
#[derive(Debug, Clone, PartialEq)]
pub struct Listener {
    pub addr: String,
    pub pid: u32,
}

/// 解析 `netstat -ano` 的輸出，列出所有在 `port` 上接聽的位址。欄位以空白區隔；
/// 本地位址是第 2 欄（IPv6 帶方括號），埠取最後一個冒號之後；PID 是最後一欄。
pub fn parse_listeners(output: &str, port: u16) -> Vec<Listener> {
    let mut found = Vec::new();
    for line in output.lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        // 欄位：Proto  Local  Foreign  State  PID。
        // 不比對 "LISTENING" 這個字：它在非英文版 Windows 上會被翻譯。接聽中的行，
        // 外部位址一定是 0.0.0.0:0 或 [::]:0（埠為 0）；UDP 行只有 4 欄，會被欄數擋掉。
        if cols.len() < 5 || !cols[0].starts_with("TCP") || !cols[2].ends_with(":0") {
            continue;
        }
        let Some((addr, p)) = cols[1].rsplit_once(':') else { continue };
        if p.parse::<u16>().ok() != Some(port) {
            continue;
        }
        if let Ok(pid) = cols[cols.len() - 1].parse::<u32>() {
            found.push(Listener {
                addr: addr.trim_start_matches('[').trim_end_matches(']').to_string(),
                pid,
            });
        }
    }
    found
}

fn is_wildcard(addr: &str) -> bool {
    addr == "0.0.0.0" || addr == "::"
}

fn normalize(addr: &str) -> String {
    let a = addr.trim().trim_start_matches('[').trim_end_matches(']').to_ascii_lowercase();
    if a == "localhost" { "127.0.0.1".to_string() } else { a }
}

/// 要綁 `bind_host` 時，在 `listener_addr` 上接聽的行程會不會擋住。
/// 任一邊是萬用位址（`0.0.0.0`、`::`）就衝突；否則位址要相同才衝突。
/// 不是 IP 也不是 `localhost` 的主機名稱無法比對，保守地當作衝突。
pub fn conflicts(bind_host: &str, listener_addr: &str) -> bool {
    let bind = normalize(bind_host);
    let listener = normalize(listener_addr);
    if is_wildcard(&bind) || is_wildcard(&listener) || bind == listener {
        return true;
    }
    if bind == "127.0.0.1" && listener == "::1" {
        return false;
    }
    bind.parse::<std::net::IpAddr>().is_err()
}

/// 要綁 `host:port` 時擋住的那個行程的 PID（沒有就 `None`）。
/// 同一個埠常有好幾個接聽者綁不同位址（例如 Tailscale 綁 100.x、別的程式綁 127.0.0.1），
/// 所以不能只看埠，要看位址會不會衝突。
pub fn parse_netstat_for(output: &str, host: &str, port: u16) -> Option<u32> {
    parse_listeners(output, port)
        .into_iter()
        .find(|l| conflicts(host, &l.addr))
        .map(|l| l.pid)
}

/// 不管位址，在這個埠上接聽的第一個行程的 PID。
pub fn parse_netstat(output: &str, port: u16) -> Option<u32> {
    parse_netstat_for(output, "0.0.0.0", port)
}

/// 解析 `tasklist /FI "PID eq N" /FO CSV /NH` 的輸出，回該 PID 的映像名稱。
/// 沒有符合的行程（例如 `INFO: No tasks are running...`）回 `None`。
pub fn parse_tasklist_csv(output: &str, pid: u32) -> Option<String> {
    for line in output.lines() {
        let fields = csv_fields(line);
        if fields.len() < 2 {
            continue;
        }
        if fields[1] == pid.to_string() {
            return Some(fields[0].to_string());
        }
    }
    None
}

/// 找擋住 `host:port` 的行程：先 `netstat -ano` 找接聽中且位址會衝突的 PID，
/// 再用 `tasklist /FI "PID eq N" /FO CSV /NH` 取名稱。沒有人擋回 `None`。
/// 指令找不到或跑失敗一律回 `None`，不 panic。
pub fn find_owner(host: &str, port: u16) -> Option<PortOwner> {
    let pid = run_netstat(host, port)?;
    let name = run_tasklist(pid).unwrap_or_else(|| "unknown".to_string());
    Some(PortOwner { pid, name })
}

/// 真的綁一次 `(host, port)` 再立刻釋放，確認這個位址埠組能綁。
/// 失敗時 `Err` 內放系統的錯誤文字：Basalt 對任何綁定失敗都只印
/// `port N is in use`，不能靠它區分「埠被占用」與「位址不屬於這台電腦」。
pub fn can_bind(host: &str, port: u16) -> Result<(), String> {
    match std::net::TcpListener::bind((host, port)) {
        Ok(listener) => {
            drop(listener);
            Ok(())
        }
        Err(e) => Err(e.to_string()),
    }
}

/// 跑 `netstat -ano -p TCP` 並解析出占用 `port` 的 PID。
fn run_netstat(host: &str, port: u16) -> Option<u32> {
    // 不加 -p TCP：那樣只列 IPv4，會漏掉 [::]:埠 的接聽（雙堆疊程式占著埠時就是這種）。
    let output = Command::new("netstat")
        .arg("-ano")
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    parse_netstat_for(&String::from_utf8_lossy(&output.stdout), host, port)
}

/// 跑 `tasklist /FI "PID eq N" /FO CSV /NH` 並解析映像名稱。
fn run_tasklist(pid: u32) -> Option<String> {
    let output = Command::new("tasklist")
        .arg("/FI")
        .arg(format!("PID eq {}", pid))
        .arg("/FO")
        .arg("CSV")
        .arg("/NH")
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    parse_tasklist_csv(&String::from_utf8_lossy(&output.stdout), pid)
}

/// 極簡 CSV 單行解析：處理帶引號的欄位與 `""` 跳脫（`"2,345 K"` 之類）。
fn csv_fields(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                if in_quotes {
                    if chars.peek() == Some(&'"') {
                        chars.next();
                        field.push('"');
                    } else {
                        in_quotes = false;
                    }
                } else {
                    in_quotes = true;
                }
            }
            ',' if !in_quotes => fields.push(std::mem::take(&mut field)),
            _ => field.push(c),
        }
    }
    fields.push(field);
    fields
}

#[cfg(test)]
mod tests {
    // fixture：真實格式的 `netstat -ano -p TCP` 輸出（欄位以空白分隔）。
    const NETSTAT: &str = "Active Connections\n\
  Proto  Local Address          Foreign Address        State           PID\n\
  TCP    0.0.0.0:8080           0.0.0.0:0              LISTENING       4321\n\
  TCP    [::]:8080              [::]:0                 LISTENING       4321\n\
  TCP    127.0.0.1:80           127.0.0.1:50321        ESTABLISHED     999\n\
  TCP    127.0.0.1:8080         127.0.0.1:50321        ESTABLISHED     4321\n";

    #[test]
    fn parse_netstat_finds_the_listener() {
        assert_eq!(super::parse_netstat(NETSTAT, 8080), Some(4321));
    }

    #[test]
    fn port_80_does_not_match_8080() {
        // 8080 的 LISTENING 在 0.0.0.0 與 [::]；127.0.0.1:80 是 ESTABLISHED，不能誤判成 80 的 LISTENING。
        assert_eq!(super::parse_netstat(NETSTAT, 80), None);
    }

    #[test]
    fn parse_netstat_returns_none_when_free() {
        assert_eq!(super::parse_netstat(NETSTAT, 9999), None);
        assert_eq!(super::parse_netstat("", 8080), None);
    }

    #[test]
    fn an_ipv6_only_listener_is_found() {
        let out = "  TCP    [::]:8080              [::]:0                 LISTENING       777
";
        assert_eq!(super::parse_netstat(out, 8080), Some(777));
    }

    #[test]
    fn a_translated_state_word_does_not_hide_the_listener() {
        // 非英文版 Windows：狀態欄不是 LISTENING。仍要靠外部位址埠為 0 認出接聽中的行。
        let out = "  TCP    0.0.0.0:8080           0.0.0.0:0              接聽            4321
  TCP    127.0.0.1:8080         127.0.0.1:50321        已建立          999
";
        assert_eq!(super::parse_netstat(out, 8080), Some(4321));
    }

    #[test]
    fn udp_rows_and_connections_to_a_port_are_ignored() {
        let out = "  UDP    0.0.0.0:8080           *:*                                    555
  TCP    10.0.0.5:50000         10.0.0.9:8080          ESTABLISHED     666
";
        assert_eq!(super::parse_netstat(out, 8080), None);
    }

    // 真實情況：同一個埠上有三個接聽者，各綁不同位址（Tailscale 與 Strata 的 47831）。
    const SHARED_PORT: &str = "  TCP    100.101.102.103:47831    0.0.0.0:0              LISTENING       9280
  TCP    127.0.0.1:47831        0.0.0.0:0              LISTENING       17240
  TCP    [fd7a:115c:a1e0::5678:9abc]:47831  [::]:0     LISTENING       9280
";

    #[test]
    fn the_owner_is_the_listener_on_the_address_we_would_bind() {
        assert_eq!(super::parse_netstat_for(SHARED_PORT, "127.0.0.1", 47831), Some(17240));
        assert_eq!(super::parse_netstat_for(SHARED_PORT, "localhost", 47831), Some(17240));
        assert_eq!(super::parse_netstat_for(SHARED_PORT, "100.101.102.103", 47831), Some(9280));
        // 別的位址（區網 IP）沒人擋。
        assert_eq!(super::parse_netstat_for(SHARED_PORT, "192.168.1.50", 47831), None);
    }

    #[test]
    fn binding_a_wildcard_is_blocked_by_any_listener_on_the_port() {
        assert_eq!(super::parse_netstat_for(SHARED_PORT, "0.0.0.0", 47831), Some(9280));
    }

    #[test]
    fn a_wildcard_listener_blocks_every_specific_address() {
        let out = "  TCP    0.0.0.0:8080           0.0.0.0:0              LISTENING       4321
";
        assert_eq!(super::parse_netstat_for(out, "127.0.0.1", 8080), Some(4321));
        assert_eq!(super::parse_netstat_for(out, "100.101.102.103", 8080), Some(4321));
    }

    #[test]
    fn ipv6_loopback_listener_does_not_block_ipv4_loopback() {
        let out = "  TCP    [::1]:8080             [::]:0                 LISTENING       4321
";
        assert_eq!(super::parse_netstat_for(out, "127.0.0.1", 8080), None);
    }

    #[test]
    fn parse_tasklist_reads_the_image_name() {
        let csv = "\"basalt.exe\",\"1234\",\"Console\",\"1\",\"2,345 K\"\n";
        assert_eq!(super::parse_tasklist_csv(csv, 1234).as_deref(), Some("basalt.exe"));
    }

    #[test]
    fn parse_tasklist_handles_no_match() {
        let csv = "INFO: No tasks are running which match the specified criteria.\n";
        assert_eq!(super::parse_tasklist_csv(csv, 1234), None);
    }

    #[test]
    fn can_bind_succeeds_on_a_free_loopback_port() {
        // 先綁埠 0 取得一個空閒埠，放掉後 can_bind 應該成功。
        let probe = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = probe.local_addr().unwrap().port();
        drop(probe);
        assert!(super::can_bind("127.0.0.1", port).is_ok());
    }

    #[test]
    fn can_bind_fails_when_the_port_is_taken() {
        let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = taken.local_addr().unwrap().port();
        let result = super::can_bind("127.0.0.1", port);
        drop(taken);
        assert!(result.is_err());
    }

    #[test]
    fn can_bind_fails_for_an_address_not_on_this_pc() {
        // 192.0.2.0/24 保留給文件範例，不會是本機位址。
        assert!(super::can_bind("192.0.2.1", 8080).is_err());
    }
}