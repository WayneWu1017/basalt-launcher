use crate::settings::Settings;

/// `http://<host>:<port>`，結尾不帶 `/`。啟動器要連自己的 Basalt，
/// 所以監聽所有介面的 host（`0.0.0.0`、`::`）一律改走 loopback `127.0.0.1`；
/// 含冒號但沒被括號包住的 IPv6 位址（如 `::1`）加中括號。host 前後空白會被去掉。
pub fn base_url(s: &Settings) -> String {
    let host = s.host.trim();
    // `[::]` is the same wildcard as `::`, just written the way it appears inside a URL.
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    let host = match bare {
        "0.0.0.0" | "::" => "127.0.0.1".to_string(),
        other => {
            if other.contains(':') && !other.starts_with('[') && !other.ends_with(']') {
                format!("[{}]", other)
            } else {
                other.to_string()
            }
        }
    };
    format!("http://{}:{}", host, s.port)
}

/// 給 webview 載入的網址：`base_url` 加結尾 `/`。
pub fn view_url(s: &Settings) -> String {
    format!("{}/", base_url(s))
}

/// webview 在頁面載入前執行的 JavaScript，把 key 放進 sessionStorage。
/// key 用 `serde_json::to_string` 編碼，所以引號、反斜線、換行都被轉義，
/// 無法跳出字串常量。
pub fn key_init_script(key: &str) -> String {
    let encoded = serde_json::to_string(key).unwrap_or_default();
    format!("try{{sessionStorage.setItem(\"basalt.key\",{})}}catch(e){{}}", encoded)
}

/// 注入控制視窗所有 frame 的 JavaScript：只跟 `http://tauri.localhost` 這個來源收發訊息，
/// 內嵌的 Basalt 頁面據此向啟動器要 key（內容見 `ui/frame.js`）。
pub fn frame_key_script() -> &'static str {
    include_str!("../ui/frame.js")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_script_only_talks_to_the_launcher_origin() {
        let script = frame_key_script();
        assert!(script.contains("http://tauri.localhost"));
        assert!(!script.contains("\"*\""));
    }

    fn settings(host: &str, port: u16) -> Settings {
        Settings {
            host: host.to_string(),
            port,
            ..Default::default()
        }
    }

    #[test]
    fn view_url_cases() {
        assert_eq!(view_url(&settings("127.0.0.1", 8080)), "http://127.0.0.1:8080/");
        assert_eq!(view_url(&settings("0.0.0.0", 8080)), "http://127.0.0.1:8080/");
        assert_eq!(view_url(&settings("::", 8080)), "http://127.0.0.1:8080/");
        assert_eq!(view_url(&settings("[::]", 8080)), "http://127.0.0.1:8080/");
        assert_eq!(view_url(&settings("[::1]", 8080)), "http://[::1]:8080/");
        assert_eq!(
            view_url(&settings("100.101.102.103", 9000)),
            "http://100.101.102.103:9000/"
        );
        assert_eq!(view_url(&settings("::1", 8080)), "http://[::1]:8080/");
        assert_eq!(view_url(&settings("localhost", 8080)), "http://localhost:8080/");
    }

    #[test]
    fn base_url_has_no_trailing_slash() {
        for (host, port) in [
            ("127.0.0.1", 8080),
            ("0.0.0.0", 8080),
            ("::", 8080),
            ("100.101.102.103", 9000),
            ("::1", 8080),
            ("localhost", 8080),
        ] {
            let s = settings(host, port);
            let view = view_url(&s);
            let base = base_url(&s);
            assert_eq!(view.strip_suffix('/'), Some(base.as_str()));
            assert!(!base.ends_with('/'), "base_url 不應以 / 結尾：{}", base);
        }
    }

    #[test]
    fn host_whitespace_is_trimmed() {
        assert_eq!(view_url(&settings("  0.0.0.0 ", 8080)), "http://127.0.0.1:8080/");
        assert_eq!(base_url(&settings("  0.0.0.0 ", 8080)), "http://127.0.0.1:8080");
    }

    #[test]
    fn init_script_escapes_the_key() {
        let script = key_init_script(r#"a"b\c"#);
        assert_eq!(
            script,
            // serde_json::to_string 會把 `"` 轉成 \" 、把 `\` 轉成 \\。
            r#"try{sessionStorage.setItem("basalt.key","a\"b\\c")}catch(e){}"#
        );
    }

    #[test]
    fn init_script_cannot_break_out_of_the_string() {
        let key = "x\"); alert(1); (\"\n</script>";
        let script = key_init_script(key);
        assert!(!script.contains('\n'), "腳本不應含原始换行：{}", script);

        // 把字串常量從腳本裡解出来，用 JSON 解碼後應等于原 key。
        let marker = "\"basalt.key\",";
        let start = script.find(marker).unwrap() + marker.len();
        let end = script.rfind(")}catch(e){}").unwrap();
        let literal = &script[start..end];
        let decoded: String = serde_json::from_str(literal).expect("字串常量應是合法 JSON");
        assert_eq!(decoded, key);

        // key 裡的每個 `"` 在字串常量内都以反斜杠開頭（被轉義）：
        // 用位元組扫描，`\` 會跳過後一字元；除首尾界引号外不得出現 `"`。
        let b = literal.as_bytes();
        assert_eq!(b.first(), Some(&b'"'), "應以引号開頭：{}", literal);
        assert_eq!(b.last(), Some(&b'"'), "應以引号結尾：{}", literal);
        let mut i = 1usize;
        let mut unescaped: Option<usize> = None;
        while i + 1 < b.len() {
            if b[i] == b'\\' {
                i += 2;
            } else if b[i] == b'"' {
                unescaped = Some(i);
                break;
            } else {
                i += 1;
            }
        }
        assert_eq!(
            unescaped,
            None,
            "字串中間不應有未轉義的引号：{}（位置 {:?}）",
            literal,
            unescaped
        );
    }
}