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

/// Basalt 子 WebView 每次載入頁面前執行的 JavaScript：頁面來源就是 `view` 的來源時，才把 key
/// 放進 sessionStorage。網址和 key 用 `serde_json::to_string` 編碼，引號、反斜線、換行都被
/// 轉義，無法跳出字串常量。
pub fn key_init_script(view: &str, key: &str) -> String {
    let view = serde_json::to_string(view).unwrap_or_default();
    let key = serde_json::to_string(key).unwrap_or_default();
    format!("try{{if(location.origin===new URL({view}).origin)sessionStorage.setItem(\"basalt.key\",{key})}}catch(e){{}}")
}

/// Basalt 子 WebView 只能停在 `view` 的來源（加上瀏覽器自己的 `about:blank`）。
pub fn may_navigate(view: &str, url: &str) -> bool {
    if url == "about:blank" {
        return true;
    }
    match (tauri::Url::parse(view), tauri::Url::parse(url)) {
        (Ok(view), Ok(url)) => view.origin() == url.origin(),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn init_script_escapes_the_key_and_stays_on_the_view_origin() {
        let script = key_init_script("http://127.0.0.1:8080/", r#"a"b\c"#);
        assert_eq!(
            script,
            // serde_json::to_string 會把 `"` 轉成 \" 、把 `\` 轉成 \\。
            r#"try{if(location.origin===new URL("http://127.0.0.1:8080/").origin)sessionStorage.setItem("basalt.key","a\"b\\c")}catch(e){}"#
        );
    }

    #[test]
    fn init_script_cannot_break_out_of_the_string() {
        let key = "x\"); alert(1); (\"\n</script>";
        let script = key_init_script("http://127.0.0.1:8080/", key);
        assert!(!script.contains('\n'), "腳本不應含原始换行：{}", script);
        // 把字串常量從腳本裡解出来，用 JSON 解碼後應等于原 key。
        let marker = "\"basalt.key\",";
        let start = script.find(marker).unwrap() + marker.len();
        let end = script.rfind(")}catch(e){}").unwrap();
        let decoded: String = serde_json::from_str(&script[start..end]).expect("字串常量應是合法 JSON");
        assert_eq!(decoded, key);
    }

    #[test]
    fn the_view_stays_on_its_own_origin() {
        let view = "http://127.0.0.1:8080/";
        for ok in ["http://127.0.0.1:8080/", "http://127.0.0.1:8080/chat?x=1#y", "about:blank"] {
            assert!(may_navigate(view, ok), "{ok}");
        }
        for no in [
            "http://127.0.0.1:8081/",
            "http://localhost:8080/",
            "https://127.0.0.1:8080/",
            "https://example.com/",
            "http://tauri.localhost/",
            "file:///c:/x",
            "not a url",
        ] {
            assert!(!may_navigate(view, no), "{no}");
        }
        // Port 80 may be written or left out.
        assert!(may_navigate("http://127.0.0.1:80/", "http://127.0.0.1/chat"));
    }
}
