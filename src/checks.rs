use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::i18n::pick;
use crate::keyfile;
use crate::patch;
use crate::portcheck::{self, PortOwner};
use crate::settings::Settings;
use crate::tailscale::{self, TailscaleState};
use crate::vram;

#[derive(Serialize, Clone, Copy, Debug, PartialEq)]
pub enum Severity {
    Block,
    Warn,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Finding {
    pub severity: Severity,
    pub code: &'static str,
    pub message: String,
}

/// 啟動前檢查所需的探測結果；全部由 gather_facts 填入，evaluate 只讀。
#[derive(Clone, Debug)]
pub struct Facts {
    pub basalt_exe_exists: bool,
    pub config_exists: bool,
    pub key_present: bool,
    pub port_owner: Option<PortOwner>,
    pub vram_used_mib: Option<u64>,
    pub tailscale: TailscaleState,
    pub patch_present: Option<bool>,
    pub bind_error: Option<String>,
    pub missing_models: Vec<String>,
}

/// 已用 VRAM 超過這個 MiB 數只警告不擋。
const VRAM_WARN_MIB: u64 = 2048;

/// 本機位址只有 `127.0.0.1`、`localhost`、`::1`。
pub fn is_loopback(host: &str) -> bool {
    matches!(host.trim().to_ascii_lowercase().as_str(), "127.0.0.1" | "localhost" | "::1")
}

/// `host` 解析成 IPv4 且落在 100.64.0.0/10（Tailscale 使用的範圍）才為真。
pub fn is_tailscale_address(host: &str) -> bool {
    let Ok(ip) = host.trim().parse::<std::net::Ipv4Addr>() else {
        return false;
    };
    let u = u32::from(ip);
    let start = u32::from(std::net::Ipv4Addr::new(100, 64, 0, 0));
    let end = u32::from(std::net::Ipv4Addr::new(100, 127, 255, 255));
    u >= start && u <= end
}

/// 讀 `<basalt_dir>/<config_file>` 的 models[]，每個 `model` 路徑（相對的以 `basalt_dir`
/// 為基準）不存在就回一行 `<alias>: <路徑>`。設定檔讀不到或不是預期格式回空，不替 Basalt 猜。
pub fn missing_model_files(basalt_dir: &Path, config_file: &str) -> Vec<String> {
    let mut missing = Vec::new();
    let text = match std::fs::read_to_string(basalt_dir.join(config_file)) {
        Ok(text) => text,
        Err(_) => return missing,
    };
    let value: serde_json::Value = match serde_json::from_str(&text) {
        Ok(v) => v,
        Err(_) => return missing,
    };
    let Some(models) = value.get("models").and_then(|v| v.as_array()) else {
        return missing;
    };
    for model in models {
        let path = match model.get("model").and_then(|v| v.as_str()) {
            Some(p) => p,
            None => continue,
        };
        let alias = model
            .get("alias")
            .and_then(|v| v.as_str())
            .unwrap_or(path);
        let resolved = if Path::new(path).is_absolute() {
            PathBuf::from(path)
        } else {
            basalt_dir.join(path)
        };
        if !resolved.exists() {
            missing.push(format!("{}: {}", alias, path));
        }
    }
    missing
}

/// 純函式：由設定與探測結果產生所有檢查發現。不做任何 I/O。
pub fn evaluate(s: &Settings, f: &Facts) -> Vec<Finding> {
    let mut findings = Vec::new();

    if !f.basalt_exe_exists {
        findings.push(block(
            "missing_basalt",
            pick(
                "找不到 basalt.exe，請確認 Basalt 資料夾位置是否正確。",
                "Cannot find basalt.exe. Check that the Basalt folder is correct.",
            ),
        ));
    }
    if !f.config_exists {
        findings.push(block(
            "missing_config",
            pick(
                &format!(
                    "找不到設定檔 {}，請確認 Basalt 資料夾內的設定檔名稱是否正確。",
                    s.config_file
                ),
                &format!(
                    "Cannot find the config file {}. Check that the config file name in the Basalt folder is correct.",
                    s.config_file
                ),
            ),
        ));
    }
    if !is_loopback(&s.host) && !f.key_present {
        findings.push(block(
            "no_key_exposed",
            pick(
                "綁定位址不是本機且沒有 API key，任何人都能連線，請先設定 API key 或改用本機位址。",
                "The bind address is not local and there is no API key, so anyone could connect. Set an API key or use a local address.",
            ),
        ));
    }
    if let Some(owner) = &f.port_owner {
        findings.push(block(
            "port_in_use",
            pick(
                &format!(
                    "埠 {} 已被行程 {}（PID {}）占用，請關閉它或改用其他埠。",
                    s.port, owner.name, owner.pid
                ),
                &format!(
                    "Port {} is in use by {} (PID {}). Close it or use a different port.",
                    s.port, owner.name, owner.pid
                ),
            ),
        ));
    } else if let Some(err) = &f.bind_error {
        findings.push(block(
            "cannot_bind",
            pick(
                &format!(
                    "無法綁定 {}:{}（{}），請確認這個位址屬於這台電腦。",
                    s.host, s.port, err
                ),
                &format!(
                    "Cannot bind {}:{} ({}). Make sure this address belongs to this computer.",
                    s.host, s.port, err
                ),
            ),
        ));
    }
    for line in &f.missing_models {
        findings.push(block(
            "missing_model_file",
            pick(
                &format!("模型檔 {} 不存在，請修正設定檔或補上檔案。", line),
                &format!("Model file {} does not exist. Fix the config or add the file.", line),
            ),
        ));
    }
    if is_tailscale_address(&s.host) && !matches!(f.tailscale, TailscaleState::Running(_)) {
        findings.push(block(
            "tailscale_down",
            pick(
                "host 是 Tailscale 位址但 Tailscale 沒有在執行，請先啟動 Tailscale 或改用本機位址。",
                "The host is a Tailscale address but Tailscale is not running. Start Tailscale first or use a local address.",
            ),
        ));
    }
    if f.vram_used_mib.map(|m| m > VRAM_WARN_MIB).unwrap_or(false) {
        findings.push(Finding {
            severity: Severity::Warn,
            code: "vram_busy",
            message: pick(
                &format!(
                    "已用 VRAM 超過 {} MiB（目前 {} MiB），Basalt 可能載入模型失敗，請關閉其他程式。",
                    VRAM_WARN_MIB,
                    f.vram_used_mib.unwrap_or(0)
                ),
                &format!(
                    "Used VRAM is over {} MiB (currently {} MiB). Basalt may fail to load the model; close other programs.",
                    VRAM_WARN_MIB,
                    f.vram_used_mib.unwrap_or(0)
                ),
            ),
        });
    }
    if s.effort_end && f.patch_present == Some(false) {
        findings.push(Finding {
            severity: Severity::Warn,
            code: "no_patch",
            message: pick(
                "已勾 effort_end 但沒有 patch，此選項不會生效，請先套用 patch。",
                "effort_end is checked but there is no patch, so this option has no effect. Apply the patch first.",
            ),
        });
    }
    findings
}

/// 呼叫各探測函式填入 Facts。
pub fn gather_facts(s: &Settings) -> Facts {
    let basalt_dir = Path::new(&s.basalt_dir);
    let key_present = keyfile::read_key(Path::new(&s.key_file)).ok().flatten().is_some();
    let port_owner = portcheck::find_owner(&s.host, s.port);
    let bind_error = if port_owner.is_none() {
        match portcheck::can_bind(&s.host, s.port) {
            Ok(()) => None,
            Err(e) => Some(e),
        }
    } else {
        None
    };
    Facts {
        basalt_exe_exists: under(&s.basalt_dir, "bin/basalt.exe").is_some_and(|p| p.exists()),
        config_exists: under(&s.basalt_dir, &s.config_file).is_some_and(|p| p.exists()),
        key_present,
        port_owner,
        vram_used_mib: vram::used_mib(),
        tailscale: tailscale::detect(),
        patch_present: patch::detect(basalt_dir),
        bind_error,
        missing_models: missing_model_files(basalt_dir, &s.config_file),
    }
}

/// `<basalt_dir>/<rel>`；`basalt_dir` 是空的就回 `None`。
/// 不能直接 `Path::new("").join(rel)`：那會變成相對於目前工作目錄，剛好有 bin/basalt.exe 就會誤判成找到。
fn under(basalt_dir: &str, rel: &str) -> Option<PathBuf> {
    if basalt_dir.trim().is_empty() {
        return None;
    }
    Some(Path::new(basalt_dir).join(rel))
}

/// 有至少一個 Block 就回 true。
pub fn has_block(findings: &[Finding]) -> bool {
    findings.iter().any(|f| f.severity == Severity::Block)
}

fn block(code: &'static str, message: impl Into<String>) -> Finding {
    Finding {
        severity: Severity::Block,
        code,
        message: message.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{self, Lang};
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    static COUNTER: AtomicUsize = AtomicUsize::new(0);

    fn temp_dir(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "basalt-launcher-checks-{}-{}-{}-{}",
            name,
            std::process::id(),
            nanos,
            n
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn cleanup(dir: &Path) {
        let _ = fs::remove_dir_all(dir);
    }

    /// 全部通過的事實：本機 host、有 key、exe 與設定檔都在、無占用、VRAM 未知、無 patch 需求。
    fn clean_facts() -> Facts {
        Facts {
            basalt_exe_exists: true,
            config_exists: true,
            key_present: true,
            port_owner: None,
            vram_used_mib: None,
            tailscale: TailscaleState::NotInstalled,
            patch_present: None,
            bind_error: None,
            missing_models: Vec::new(),
        }
    }

    fn codes(findings: &[Finding]) -> Vec<&'static str> {
        findings.iter().map(|f| f.code).collect()
    }

    fn block_of<'a>(findings: &'a [Finding], code: &str) -> Option<&'a Finding> {
        findings
            .iter()
            .find(|f| f.code == code && f.severity == Severity::Block)
    }

    #[test]
    fn an_empty_basalt_dir_is_never_resolved_against_the_current_directory() {
        assert_eq!(under("", "bin/basalt.exe"), None);
        assert_eq!(under("   ", "basalt_config.json"), None);
        assert_eq!(
            under("D:/basalt", "basalt_config.json"),
            Some(PathBuf::from("D:/basalt").join("basalt_config.json"))
        );
    }

    #[test]
    fn loopback_hosts() {
        assert!(is_loopback("127.0.0.1"));
        assert!(is_loopback("localhost"));
        assert!(is_loopback("::1"));
        assert!(!is_loopback("0.0.0.0"));
        assert!(!is_loopback("100.1.2.3"));
        assert!(!is_loopback("::"));
    }

    #[test]
    fn exposed_host_without_key_blocks() {
        let s = Settings {
            host: "0.0.0.0".to_string(),
            ..Default::default()
        };
        let f = Facts {
            key_present: false,
            ..clean_facts()
        };
        let findings = evaluate(&s, &f);
        let found = block_of(&findings, "no_key_exposed");
        assert!(found.is_some(), "應有 no_key_exposed 且為 Block：{:?}", codes(&findings));
    }

    #[test]
    fn exposed_host_with_key_is_fine() {
        let s = Settings {
            host: "0.0.0.0".to_string(),
            ..Default::default()
        };
        let findings = evaluate(&s, &clean_facts());
        assert!(
            !codes(&findings).contains(&"no_key_exposed"),
            "有 key 時不應報 no_key_exposed：{:?}",
            codes(&findings)
        );
        assert!(!has_block(&findings));
    }

    #[test]
    fn loopback_without_key_is_fine() {
        let s = Settings {
            host: "127.0.0.1".to_string(),
            ..Default::default()
        };
        let f = Facts {
            key_present: false,
            ..clean_facts()
        };
        let findings = evaluate(&s, &f);
        assert!(!codes(&findings).contains(&"no_key_exposed"));
        assert!(!has_block(&findings));
    }

    #[test]
    fn port_in_use_blocks_and_names_the_owner() {
        let s = Settings::default();
        let f = Facts {
            port_owner: Some(PortOwner {
                pid: 4321,
                name: "ollama.exe".to_string(),
            }),
            ..clean_facts()
        };
        let findings = evaluate(&s, &f);
        let found = block_of(&findings, "port_in_use");
        assert!(found.is_some(), "應有 port_in_use：{:?}", codes(&findings));
        let msg = found.unwrap().message.as_str();
        assert!(msg.contains("ollama.exe"), "訊息應含行程名稱：{}", msg);
        assert!(msg.contains("4321"), "訊息應含 PID：{}", msg);
    }

    #[test]
    fn unbindable_address_blocks() {
        let s = Settings {
            host: "192.0.2.1".to_string(),
            ..Default::default()
        };
        let f = Facts {
            bind_error: Some("The requested address is not valid in its context".to_string()),
            ..clean_facts()
        };
        let findings = evaluate(&s, &f);
        let found = block_of(&findings, "cannot_bind");
        assert!(found.is_some(), "應有 cannot_bind：{:?}", codes(&findings));
        assert!(
            found.unwrap().message.contains("192.0.2.1"),
            "訊息應含 host：{}",
            found.unwrap().message
        );

        // 有 port_owner 時只出 port_in_use，不重複報 cannot_bind。
        let f = Facts {
            port_owner: Some(PortOwner {
                pid: 111,
                name: "busy.exe".to_string(),
            }),
            bind_error: Some("nope".to_string()),
            ..clean_facts()
        };
        let findings = evaluate(&s, &f);
        assert!(codes(&findings).contains(&"port_in_use"));
        assert!(
            !codes(&findings).contains(&"cannot_bind"),
            "已有 port_owner 時不應再報 cannot_bind：{:?}",
            codes(&findings)
        );
    }

    #[test]
    fn missing_model_file_blocks_and_names_it() {
        let s = Settings::default();
        let f = Facts {
            missing_models: vec!["flash-next-xxs: models/x.basalt".to_string()],
            ..clean_facts()
        };
        let findings = evaluate(&s, &f);
        let found = block_of(&findings, "missing_model_file");
        assert!(found.is_some(), "應有 missing_model_file：{:?}", codes(&findings));
        assert!(
            found.unwrap().message.contains("flash-next-xxs"),
            "訊息應含 alias：{}",
            found.unwrap().message
        );
    }

    #[test]
    fn missing_model_files_reads_the_config() {
        let dir = temp_dir("models");
        let models = dir.join("models");
        fs::create_dir_all(&models).unwrap();
        fs::write(models.join("a.basalt"), "ok").unwrap();

        let missing_abs = dir.join("nowhere").join("gone.basalt");
        let abs_text = missing_abs.to_string_lossy().into_owned();

        let config = serde_json::json!({
            "models": [
                { "alias": "alpha", "model": "models/a.basalt" },
                { "alias": "flash-next-xxs", "model": "models/missing.basalt" },
                { "alias": "gamma", "model": abs_text }
            ]
        });
        fs::write(dir.join("basalt_config.json"), config.to_string()).unwrap();

        let found = missing_model_files(&dir, "basalt_config.json");
        assert_eq!(found.len(), 2, "只應回兩個不存在的：{:?}", found);
        assert!(found.iter().any(|line| line.starts_with("flash-next-xxs:")), "{:?}", found);
        assert!(found.iter().any(|line| line.starts_with("gamma:")), "{:?}", found);
        assert!(
            !found.iter().any(|line| line.contains("alpha")),
            "存在的模型不應回傳：{:?}",
            found
        );

        // 設定檔缺 → 空。
        assert!(missing_model_files(&dir, "no-such-config.json").is_empty());

        // 不是 JSON → 空。
        fs::write(dir.join("bad.json"), "this is not json").unwrap();
        assert!(missing_model_files(&dir, "bad.json").is_empty());

        cleanup(&dir);
    }

    #[test]
    fn missing_exe_and_config_block() {
        let s = Settings::default();
        let f = Facts {
            basalt_exe_exists: false,
            config_exists: false,
            ..clean_facts()
        };
        let findings = evaluate(&s, &f);
        assert!(block_of(&findings, "missing_basalt").is_some(), "{:?}", codes(&findings));
        assert!(block_of(&findings, "missing_config").is_some(), "{:?}", codes(&findings));
    }

    #[test]
    fn cgnat_range_boundaries() {
        assert!(is_tailscale_address("100.64.0.0"));
        assert!(is_tailscale_address("100.127.255.255"));
        assert!(!is_tailscale_address("100.63.255.255"));
        assert!(!is_tailscale_address("100.128.0.0"));
        assert!(!is_tailscale_address("10.0.0.1"));
        assert!(!is_tailscale_address("example.test"));
    }

    #[test]
    fn tailscale_host_but_down_blocks() {
        let s = Settings {
            host: "100.101.102.103".to_string(),
            ..Default::default()
        };
        for state in [
            TailscaleState::NotRunning("Stopped".to_string()),
            TailscaleState::NotInstalled,
        ] {
            let f = Facts {
                tailscale: state.clone(),
                ..clean_facts()
            };
            let findings = evaluate(&s, &f);
            assert!(
                block_of(&findings, "tailscale_down").is_some(),
                "tailscale {:?} 應出 tailscale_down：{:?}",
                state,
                codes(&findings)
            );
        }
    }

    #[test]
    fn tailscale_host_while_running_is_fine() {
        let s = Settings {
            host: "100.101.102.103".to_string(),
            ..Default::default()
        };
        let f = Facts {
            tailscale: TailscaleState::Running(crate::tailscale::TailscaleInfo {
                ipv4: "100.101.102.103".to_string(),
                dns_name: "host.tail1234.ts.net".to_string(),
            }),
            ..clean_facts()
        };
        let findings = evaluate(&s, &f);
        assert!(!codes(&findings).contains(&"tailscale_down"));
        assert!(!has_block(&findings));
    }

    #[test]
    fn vram_over_2048_warns_but_does_not_block() {
        let s = Settings::default();
        let f = Facts {
            vram_used_mib: Some(3000),
            ..clean_facts()
        };
        let findings = evaluate(&s, &f);
        let warn = findings
            .iter()
            .find(|x| x.code == "vram_busy")
            .expect("應有 vram_busy");
        assert_eq!(warn.severity, Severity::Warn);
        assert!(!has_block(&findings), "VRAM 超過只警告，不擋");
    }

    #[test]
    fn vram_exactly_2048_is_fine() {
        let s = Settings::default();
        let f = Facts {
            vram_used_mib: Some(2048),
            ..clean_facts()
        };
        let findings = evaluate(&s, &f);
        assert!(!codes(&findings).contains(&"vram_busy"));
    }

    #[test]
    fn unknown_vram_is_silent() {
        let s = Settings::default();
        let f = Facts {
            vram_used_mib: None,
            ..clean_facts()
        };
        let findings = evaluate(&s, &f);
        assert!(!codes(&findings).contains(&"vram_busy"));
    }

    #[test]
    fn effort_end_without_patch_warns() {
        let s = Settings {
            effort_end: true,
            ..Default::default()
        };
        let f = Facts {
            patch_present: Some(false),
            ..clean_facts()
        };
        let findings = evaluate(&s, &f);
        let warn = findings
            .iter()
            .find(|x| x.code == "no_patch")
            .expect("應有 no_patch");
        assert_eq!(warn.severity, Severity::Warn);
        assert!(!has_block(&findings), "沒有 patch 只警告，不擋");
    }

    #[test]
    fn effort_end_with_patch_is_fine() {
        let s = Settings {
            effort_end: true,
            ..Default::default()
        };
        let f = Facts {
            patch_present: Some(true),
            ..clean_facts()
        };
        let findings = evaluate(&s, &f);
        assert!(!codes(&findings).contains(&"no_patch"));
    }

    #[test]
    fn all_clear_gives_no_findings() {
        let findings = evaluate(&Settings::default(), &clean_facts());
        assert!(findings.is_empty(), "全部通過時不應有任何發現：{:?}", codes(&findings));
        assert!(!has_block(&findings));
    }

    #[test]
    fn has_block_only_for_block() {
        assert!(!has_block(&[]));
        let warns = vec![Finding {
            severity: Severity::Warn,
            code: "vram_busy",
            message: "警告".to_string(),
        }];
        assert!(!has_block(&warns));
        let blocks = vec![Finding {
            severity: Severity::Block,
            code: "port_in_use",
            message: "擋下".to_string(),
        }];
        assert!(has_block(&blocks));
    }

    #[test]
    fn every_finding_message_is_english_without_cjk() {
        // 一組事實同時觸發 evaluate 所有可能的 code。
        let s = Settings {
            host: "0.0.0.0".to_string(),
            effort_end: true,
            ..Default::default()
        };
        let f = Facts {
            basalt_exe_exists: false,
            config_exists: false,
            key_present: false,
            port_owner: Some(PortOwner {
                pid: 4321,
                name: "ollama.exe".to_string(),
            }),
            vram_used_mib: Some(3000),
            tailscale: TailscaleState::NotRunning("Stopped".to_string()),
            patch_present: Some(false),
            bind_error: None,
            missing_models: vec!["flash-next-xxs: models/x.basalt".to_string()],
        };
        let all_codes = ["missing_basalt", "missing_config", "no_key_exposed", "port_in_use", "missing_model_file", "vram_busy", "no_patch"];
        let distinct = ["missing_basalt", "missing_config", "no_key_exposed", "port_in_use", "missing_model_file", "tailscale_down", "cannot_bind", "vram_busy", "no_patch"];

        i18n::with_lang(Lang::En, || {
            let findings = evaluate(&s, &f);
            let found_codes: Vec<&str> = findings.iter().map(|x| x.code).collect();
            for c in all_codes {
                assert!(found_codes.contains(&c), "應有 {}: {:?}", c, found_codes);
            }
            assert_eq!(findings.len(), all_codes.len());
            for finding in &findings {
                assert!(!i18n::has_cjk(&finding.message), "{} 的英文訊息含中文：{}", finding.code, finding.message);
            }

            // cannot_bind 與 tailscale_down 各有自己的觸發條件。
            let s2 = Settings {
                host: "192.0.2.1".to_string(),
                ..Default::default()
            };
            let f2 = Facts {
                bind_error: Some("not valid".to_string()),
                ..clean_facts()
            };
            let findings = evaluate(&s2, &f2);
            assert!(codes(&findings).contains(&"cannot_bind"));
            assert!(!i18n::has_cjk(&findings[0].message), "{}", findings[0].message);

            let s3 = Settings {
                host: "100.101.102.103".to_string(),
                ..Default::default()
            };
            let findings = evaluate(&s3, &clean_facts());
            let ts = block_of(&findings, "tailscale_down").expect("應有 tailscale_down");
            assert!(!i18n::has_cjk(&ts.message), "{}", ts.message);

            let mut found_codes = codes(&evaluate(&s, &f));
            found_codes.extend(codes(&evaluate(&s2, &f2)));
            found_codes.push("tailscale_down");
            for c in distinct {
                assert!(found_codes.contains(&c), "應觸發 {}: {:?}", c, found_codes);
            }
        });
    }

    #[test]
    fn the_same_facts_in_chinese_still_give_chinese_messages() {
        let s = Settings {
            host: "0.0.0.0".to_string(),
            effort_end: true,
            ..Default::default()
        };
        let f = Facts {
            basalt_exe_exists: false,
            config_exists: false,
            key_present: false,
            vram_used_mib: Some(3000),
            patch_present: Some(false),
            ..clean_facts()
        };
        i18n::with_lang(Lang::ZhTw, || {
            let findings = evaluate(&s, &f);
            assert!(!findings.is_empty());
            for finding in &findings {
                assert!(i18n::has_cjk(&finding.message), "{} 的中文訊息應含中文：{}", finding.code, finding.message);
            }
        });
    }
}