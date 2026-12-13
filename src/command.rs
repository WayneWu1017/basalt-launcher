use std::ffi::OsString;
use std::path::PathBuf;

use crate::i18n::pick;
use crate::settings::Settings;

/// 要啟動的子行程：程式路徑、參數列、環境變數、工作目錄。
#[derive(Debug)]
pub struct LaunchSpec {
    pub program: PathBuf,
    pub args: Vec<OsString>,
    pub env: Vec<(String, String)>,
    pub cwd: PathBuf,
}

/// 依 `Settings` 組出啟動 `basalt.exe` 的命令，不經 shell、不拼接字串。
///
/// `program = <basalt_dir>\bin\basalt.exe`，`cwd = basalt_dir`；參數順序為
/// `serve --config <basalt_dir\config_file> --host <host> --port <port>`，
/// 接著每個 `allowed_hosts` 一組 `--allowed-host <名稱>`，`has_key` 為真才加
/// `--api-key-file <key_file>`；`vision` 為真時加 `--vision dynamic`、`idle_unload_min` 不為 0 時
/// 加 `--idle-unload <分鐘×60>`、`conversation_cache_gib` 不為 0 時加
/// `--conversation-cache-mib <GiB×1024>`（`extra_args` 裡又有該旗標則回 `Err`），
/// 最後是 `extra_args` 的斷詞結果。
///
/// 注意：`extra_args` 用 `shell_words` 的 POSIX 規則斷詞，未加引號的反斜線是
/// 跳脫字元。想在參數裡放 Windows 路徑（如 `C:\x\y`），必須寫成雙反斜線
/// （`C:\\x\\y`）或改用正斜線（`C:/x/y`）。
pub fn build(s: &Settings, has_key: bool) -> Result<LaunchSpec, String> {
    /// `extra_args` 斷詞後是否已有這個旗標（`--flag` 或 `--flag=...`）。
    fn extra_has_flag(extra: &[String], flag: &str) -> bool {
        extra
            .iter()
            .any(|w| w == flag || w.starts_with(&format!("{}=", flag)))
    }

    if s.basalt_dir.trim().is_empty() {
        return Err(pick(
            "basalt_dir 不可為空，請先設定 Basalt 安裝目錄",
            "basalt_dir is empty. Set the Basalt installation folder first.",
        ));
    }
    for var in &s.env {
        if var.name.is_empty() {
            return Err(pick(
                "環境變數名稱不可為空",
                "Environment variable name cannot be empty.",
            ));
        }
        if var.name.contains('=') {
            return Err(pick(
                &format!("環境變數名稱不可含 '='：{}", var.name),
                &format!("Environment variable name cannot contain '=': {}", var.name),
            ));
        }
        if var.name.chars().any(char::is_whitespace) {
            return Err(pick(
                &format!("環境變數名稱不可含空白：{}", var.name),
                &format!("Environment variable name cannot contain whitespace: {}", var.name),
            ));
        }
    }
    if s.effort_end && s.env.iter().any(|v| v.name == "BASALT_EFFORT_END") {
        return Err(pick(
            "env 表已有 BASALT_EFFORT_END，與 effort_end 勾選衝突；請改用勾選或刪除該環境變數",
            "The env list already has BASALT_EFFORT_END, which conflicts with the effort_end checkbox. Use the checkbox or remove that environment variable.",
        ));
    }

    let basalt_dir = PathBuf::from(&s.basalt_dir);
    let mut args: Vec<OsString> = Vec::new();
    args.push(OsString::from("serve"));
    args.push(OsString::from("--config"));
    args.push(basalt_dir.join(&s.config_file).into_os_string());
    args.push(OsString::from("--host"));
    args.push(OsString::from(&s.host));
    args.push(OsString::from("--port"));
    args.push(OsString::from(s.port.to_string()));
    for host in &s.allowed_hosts {
        args.push(OsString::from("--allowed-host"));
        args.push(OsString::from(host.as_str()));
    }
    if has_key {
        args.push(OsString::from("--api-key-file"));
        args.push(OsString::from(s.key_file.as_str()));
    }
    let extra = shell_words::split(&s.extra_args).map_err(|e| {
        pick(
            &format!("extra_args 解析失敗：{}", e),
            &format!("Failed to parse extra_args: {}", e),
        )
    })?;
    if s.vision {
        if extra_has_flag(&extra, "--vision") {
            return Err(pick(
                "額外參數已有 --vision，與看圖開關衝突；請關閉開關或刪除該參數",
                "Extra args already has --vision, which conflicts with the vision switch. Turn the switch off or remove that argument.",
            ));
        }
        args.push(OsString::from("--vision"));
        args.push(OsString::from("dynamic"));
    }
    if s.idle_unload_min != 0 {
        if extra_has_flag(&extra, "--idle-unload") {
            return Err(pick(
                "額外參數已有 --idle-unload，與「閒置自動卸載」衝突；請把該欄位設為 0 或刪除該參數",
                "Extra args already has --idle-unload, which conflicts with the Idle unload field. Set the field to 0 or remove that argument.",
            ));
        }
        args.push(OsString::from("--idle-unload"));
        args.push(OsString::from((s.idle_unload_min * 60).to_string()));
    }
    if s.conversation_cache_gib != 0 {
        if extra_has_flag(&extra, "--conversation-cache-mib") {
            return Err(pick(
                "額外參數已有 --conversation-cache-mib，與「對話快取」衝突；請把該欄位設為 0 或刪除該參數",
                "Extra args already has --conversation-cache-mib, which conflicts with the Conversation cache field. Set the field to 0 or remove that argument.",
            ));
        }
        args.push(OsString::from("--conversation-cache-mib"));
        args.push(OsString::from((s.conversation_cache_gib * 1024).to_string()));
    }
    args.extend(extra.into_iter().map(OsString::from));

    let mut env: Vec<(String, String)> = s
        .env
        .iter()
        .map(|v| (v.name.clone(), v.value.clone()))
        .collect();
    if s.effort_end {
        env.push(("BASALT_EFFORT_END".to_string(), "1".to_string()));
    }

    Ok(LaunchSpec {
        program: basalt_dir.join("bin").join("basalt.exe"),
        args,
        env,
        cwd: basalt_dir,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{self, Lang};
    use crate::settings::EnvVar;

    #[test]
    fn default_settings_give_the_documented_command() {
        let s = Settings {
            basalt_dir: r"D:\basalt".to_string(),
            ..Default::default()
        };
        let spec = build(&s, false).unwrap();
        let expected: Vec<OsString> = [
            "serve",
            "--config",
            r"D:\basalt\basalt_config.json",
            "--host",
            "127.0.0.1",
            "--port",
            "8080",
        ]
        .iter()
        .map(OsString::from)
        .collect();
        assert_eq!(spec.args, expected);
        assert_eq!(spec.program, PathBuf::from(r"D:\basalt\bin\basalt.exe"));
        assert_eq!(spec.cwd, PathBuf::from(r"D:\basalt"));
    }

    #[test]
    fn key_is_passed_only_as_a_file_path() {
        let secret = "FAKE-SECRET-DO-NOT-LEAK";
        let s = Settings {
            basalt_dir: r"D:\basalt".to_string(),
            key_file: r"D:\keys\api-key.txt".to_string(),
            ..Default::default()
        };
        let spec = build(&s, true).unwrap();
        // 參數含 --api-key-file 與檔案路徑。
        let strs: Vec<String> = spec
            .args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        let idx = strs.iter().position(|a| a == "--api-key-file");
        assert!(idx.is_some(), "應含 --api-key-file：{:?}", strs);
        let idx = idx.unwrap();
        assert_eq!(strs[idx + 1], s.key_file);
        // 假 key 內容不出現在任何參數或環境變數裡（key 只以檔案路徑傳遞）。
        for a in &strs {
            assert!(!a.contains(secret), "參數不得含 key 內容：{}", a);
        }
        for (name, value) in &spec.env {
            assert!(!value.contains(secret), "{} 的值不得含 key 內容", name);
        }
    }

    #[test]
    fn no_key_flag_without_a_key() {
        let s = Settings {
            basalt_dir: r"D:\basalt".to_string(),
            ..Default::default()
        };
        let spec = build(&s, false).unwrap();
        assert!(!spec
            .args
            .iter()
            .any(|a| a == "--api-key-file"));
    }

    #[test]
    fn allowed_hosts_each_get_their_own_flag() {
        let s = Settings {
            basalt_dir: r"D:\basalt".to_string(),
            allowed_hosts: vec!["127.0.0.1".to_string(), "::1".to_string()],
            ..Default::default()
        };
        let spec = build(&s, false).unwrap();
        let strs: Vec<String> = spec
            .args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        // 在 --host 127.0.0.1 --port 8080 之後，每個 allowed_hosts 一組旗標。
        let port_pos = strs.iter().position(|a| a == "--port").unwrap();
        assert_eq!(
            &strs[port_pos + 2..],
            ["--allowed-host", "127.0.0.1", "--allowed-host", "::1"]
        );
    }

    #[test]
    fn effort_end_adds_the_env_var() {
        let s = Settings {
            basalt_dir: r"D:\basalt".to_string(),
            effort_end: true,
            ..Default::default()
        };
        let spec = build(&s, false).unwrap();
        assert!(spec
            .env
            .iter()
            .any(|(n, v)| n == "BASALT_EFFORT_END" && v == "1"));
    }

    #[test]
    fn effort_end_conflicts_with_a_manual_env_entry() {
        let s = Settings {
            basalt_dir: r"D:\basalt".to_string(),
            effort_end: true,
            env: vec![EnvVar {
                name: "BASALT_EFFORT_END".to_string(),
                value: "0".to_string(),
            }],
            ..Default::default()
        };
        let err = build(&s, false).unwrap_err();
        assert!(err.contains("BASALT_EFFORT_END"), "錯誤訊息應提到該變數：{}", err);
        assert!(err.contains("勾選"), "錯誤訊息應說明改用勾選：{}", err);
    }

    #[test]
    fn env_names_must_be_valid() {
        let with_env = |name: &str| Settings {
            basalt_dir: r"D:\basalt".to_string(),
            env: vec![EnvVar {
                name: name.to_string(),
                value: "1".to_string(),
            }],
            ..Default::default()
        };
        // 對照組：同樣的設定，名稱合法就要成功，證明下面的失敗是名稱造成的，不是別的欄位。
        assert!(build(&with_env("FOO_BAR"), false).is_ok());
        for name in ["", "A=B", "A B"] {
            assert!(build(&with_env(name), false).is_err(), "名稱 {:?} 應回 Err", name);
        }
    }

    #[test]
    fn extra_args_respect_quotes() {
        let s = Settings {
            basalt_dir: r"D:\basalt".to_string(),
            extra_args: "--foo \"a b\"".to_string(),
            ..Default::default()
        };
        let spec = build(&s, false).unwrap();
        let strs: Vec<String> = spec
            .args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(&strs[strs.len() - 2..], ["--foo", "a b"]);
    }

    #[test]
    fn unbalanced_extra_args_are_an_error() {
        let s = Settings {
            basalt_dir: r"D:\basalt".to_string(),
            extra_args: "--foo \"a b".to_string(),
            ..Default::default()
        };
        assert!(build(&s, false).is_err());
    }

    #[test]
    fn extra_args_backslash_is_an_escape_character() {
        // shell_words 採 POSIX 規則：未加引號的反斜線是跳脫字元，
        // 所以雙反斜線 C:\\x\\y 斷詞後回來的是 C:\x\y（各一個反斜線）。
        let s = Settings {
            basalt_dir: r"D:\basalt".to_string(),
            extra_args: r"--weights C:\\models\\x\\y".to_string(),
            ..Default::default()
        };
        let spec = build(&s, false).unwrap();
        let strs: Vec<String> = spec
            .args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(&strs[strs.len() - 2..], ["--weights", r"C:\models\x\y"]);
    }

    #[test]
    fn paths_with_spaces_and_unicode_stay_single_arguments() {
        let s = Settings {
            basalt_dir: "D:\\我的 basalt".to_string(),
            ..Default::default()
        };
        let spec = build(&s, false).unwrap();
        assert_eq!(spec.program, PathBuf::from("D:\\我的 basalt\\bin\\basalt.exe"));
        assert_eq!(spec.cwd, PathBuf::from("D:\\我的 basalt"));
        // --config 後面是單一參數，含空格與unicode也不被拆開。
        let strs: Vec<String> = spec
            .args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        let idx = strs.iter().position(|a| a == "--config").unwrap();
        assert_eq!(strs[idx + 1], "D:\\我的 basalt\\basalt_config.json");
    }

    #[test]
    fn empty_basalt_dir_is_an_error() {
        let s = Settings::default();
        assert!(build(&s, false).is_err());
    }

    fn strs(spec: &LaunchSpec) -> Vec<String> {
        spec.args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn vision_adds_dynamic() {
        let s = Settings {
            basalt_dir: r"D:\basalt".to_string(),
            vision: true,
            extra_args: "--verbose".to_string(),
            ..Default::default()
        };
        let spec = build(&s, false).unwrap();
        let args = strs(&spec);
        let idx = args.iter().position(|a| a == "--vision").expect("應含 --vision");
        assert_eq!(args[idx + 1], "dynamic");
        assert_eq!(args.last().unwrap(), "--verbose");
    }

    #[test]
    fn vision_off_adds_nothing() {
        let s = Settings {
            basalt_dir: r"D:\basalt".to_string(),
            ..Default::default()
        };
        let spec = build(&s, false).unwrap();
        assert!(!spec.args.iter().any(|a| a == "--vision"));
    }

    #[test]
    fn vision_conflicts_with_extra_args() {
        let s = Settings {
            basalt_dir: r"D:\basalt".to_string(),
            vision: true,
            extra_args: "--vision cpu".to_string(),
            ..Default::default()
        };
        let err = build(&s, false).unwrap_err();
        assert!(err.contains("--vision"), "錯誤訊息應提到 --vision：{}", err);
        let s = Settings {
            basalt_dir: r"D:\basalt".to_string(),
            vision: true,
            extra_args: "--vision=off".to_string(),
            ..Default::default()
        };
        let err = build(&s, false).unwrap_err();
        assert!(err.contains("--vision"), "錯誤訊息應提到 --vision：{}", err);
        // 開關關掉時，同樣的 extra_args 沒問題。
        let s = Settings {
            basalt_dir: r"D:\basalt".to_string(),
            vision: false,
            extra_args: "--vision cpu".to_string(),
            ..Default::default()
        };
        let spec = build(&s, false).unwrap();
        let args = strs(&spec);
        assert_eq!(&args[args.len() - 2..], ["--vision", "cpu"]);
    }

    #[test]
    fn memory_settings_add_their_flags() {
        let s = Settings {
            basalt_dir: r"D:\basalt".to_string(),
            idle_unload_min: 15,
            conversation_cache_gib: 8,
            extra_args: "--verbose".to_string(),
            ..Default::default()
        };
        let spec = build(&s, false).unwrap();
        let args = strs(&spec);
        let idx = args.iter().position(|a| a == "--idle-unload").expect("應含 --idle-unload");
        assert_eq!(args[idx + 1], "900");
        let idx = args.iter().position(|a| a == "--conversation-cache-mib").expect("應含 --conversation-cache-mib");
        assert_eq!(args[idx + 1], "8192");
        assert_eq!(args.last().unwrap(), "--verbose");
    }

    #[test]
    fn memory_settings_off_add_nothing() {
        let s = Settings {
            basalt_dir: r"D:\basalt".to_string(),
            ..Default::default()
        };
        let spec = build(&s, false).unwrap();
        assert!(!spec.args.iter().any(|a| a == "--idle-unload"));
        assert!(!spec.args.iter().any(|a| a == "--conversation-cache-mib"));
    }

    #[test]
    fn memory_settings_conflict_with_extra_args() {
        for flag in ["--idle-unload", "--conversation-cache-mib"] {
            for extra in [format!("{} 5", flag), format!("{}=5", flag)] {
                let s = Settings {
                    basalt_dir: r"D:\basalt".to_string(),
                    idle_unload_min: if flag == "--idle-unload" { 15 } else { 0 },
                    conversation_cache_gib: if flag == "--conversation-cache-mib" { 8 } else { 0 },
                    extra_args: extra.clone(),
                    ..Default::default()
                };
                let err = build(&s, false).unwrap_err();
                assert!(err.contains(flag), "錯誤訊息應提到 {}：{}", flag, err);
            }
            // 設定為 0 時，同樣的 extra_args 沒問題。
            let s = Settings {
                basalt_dir: r"D:\basalt".to_string(),
                extra_args: format!("{} 5", flag),
                ..Default::default()
            };
            assert!(build(&s, false).is_ok(), "{} 設為 0 時應成功", flag);
        }
    }

    #[test]
    fn vision_exe_in_extra_args_is_not_a_conflict() {
        let s = Settings {
            basalt_dir: r"D:\basalt".to_string(),
            vision: true,
            extra_args: "--vision-exe x.exe".to_string(),
            ..Default::default()
        };
        let spec = build(&s, false).unwrap();
        let args = strs(&spec);
        assert!(args.contains(&"--vision".to_string()));
        assert!(args.contains(&"x.exe".to_string()));
    }

    #[test]
    fn build_errors_are_english_without_cjk() {
        let empty_dir = Settings::default();
        let named = |env: Vec<EnvVar>| Settings {
            basalt_dir: r"D:\basalt".to_string(),
            env,
            ..Default::default()
        };
        let cases: Vec<(Settings, bool, &str)> = vec![
            (empty_dir, false, "basalt_dir"),
            (named(vec![EnvVar { name: "".to_string(), value: "1".to_string() }]), false, "empty"),
            (named(vec![EnvVar { name: "A=B".to_string(), value: "1".to_string() }]), false, "A=B"),
            (named(vec![EnvVar { name: "A B".to_string(), value: "1".to_string() }]), false, "A B"),
            (
                Settings {
                    basalt_dir: r"D:\basalt".to_string(),
                    effort_end: true,
                    env: vec![EnvVar { name: "BASALT_EFFORT_END".to_string(), value: "0".to_string() }],
                    ..Default::default()
                },
                false,
                "BASALT_EFFORT_END",
            ),
            (
                Settings {
                    basalt_dir: r"D:\basalt".to_string(),
                    vision: true,
                    extra_args: "--vision cpu".to_string(),
                    ..Default::default()
                },
                false,
                "--vision",
            ),
            (
                Settings {
                    basalt_dir: r"D:\basalt".to_string(),
                    idle_unload_min: 15,
                    extra_args: "--idle-unload=5".to_string(),
                    ..Default::default()
                },
                false,
                "--idle-unload",
            ),
            (
                Settings {
                    basalt_dir: r"D:\basalt".to_string(),
                    extra_args: "--foo \"a b".to_string(),
                    ..Default::default()
                },
                false,
                "extra_args",
            ),
        ];
        i18n::with_lang(Lang::En, || {
            for (s, has_key, word) in cases {
                let err = build(&s, has_key).unwrap_err();
                assert!(!i18n::has_cjk(&err), "英文錯誤含中文：{}", err);
                assert!(err.contains(word), "應含 {}: {}", word, err);
            }
        });
    }
}