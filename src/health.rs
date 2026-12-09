use serde::Serialize;

use crate::i18n::pick;

/// 一個模型的狀態（取自 Basalt 的 `/v1/models` 回應）。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ModelStatus {
    pub id: String,
    pub status: String,
}

/// 解析 `/v1/models` 的 JSON：`id` 取每個項目的 `id`，`status` 取 `status.value`，
/// 沒有就 `"unknown"`。只認 `data` 陣列；格式不對回 `Err`。
pub fn parse_models(json: &str) -> Result<Vec<ModelStatus>, String> {
    let parsed: serde_json::Value = serde_json::from_str(json).map_err(|e| {
        format!(
            "{}{e}",
            pick("無法解析模型清單 JSON: ", "Failed to parse the model list JSON: ")
        )
    })?;
    let data = parsed.get("data").and_then(|d| d.as_array()).ok_or_else(|| {
        pick(
            "模型清單缺少 data 陣列",
            "The model list has no data array",
        )
    })?;
    let mut models = Vec::new();
    for item in data {
        let Some(id) = item.get("id").and_then(|v| v.as_str()) else { continue };
        let status = item
            .get("status")
            .and_then(|s| s.get("value"))
            .and_then(|v| v.as_str())
            .unwrap_or("unknown")
            .to_string();
        models.push(ModelStatus { id: id.to_string(), status });
    }
    Ok(models)
}

/// Basalt 是否就緒：`GET {base}/health` 在 2 秒內回 200。
/// 只看 200，不看 `loaded`：實測懶載入時 `/health` 是 200 且 `"loaded": false`，
/// 不帶 key 也是 200。
pub fn is_ready(base: &str) -> bool {
    match http_get(&format!("{}/health", base.trim_end_matches('/')), None) {
        Ok((status, _)) => status == 200,
        Err(_) => false,
    }
}

/// 取模型清單。有 key 時帶 `Authorization: Bearer`。錯誤訊息不含 key。
pub fn fetch_models(base: &str, key: Option<&str>) -> Result<Vec<ModelStatus>, String> {
    let url = format!("{}/v1/models", base.trim_end_matches('/'));
    let (status, body) = http_get(&url, key)?;
    if status == 401 {
        return Err(pick(
            "API key 缺少或不正確（HTTP 401）",
            "The API key is missing or wrong (HTTP 401)",
        ));
    }
    if status != 200 {
        return Err(pick(
            &format!("取得模型清單失敗：HTTP {status}"),
            &format!("Failed to fetch the model list: HTTP {status}"),
        ));
    }
    parse_models(&body)
}

/// 發一個 GET，逾時 2 秒。回 (HTTP 狀態碼, 回應本文)。
/// 錯誤訊息只含狀態或底層錯誤，絕不引用要求位址或標頭（key 可能在標頭裡）。
fn http_get(url: &str, key: Option<&str>) -> Result<(u16, String), String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(2)))
        // 只會連這台電腦的位址：有人接聽時幾毫秒就連上；沒人接聽時 Windows 會重試到逾時才放棄
        // （實測要 2 秒），所以連線階段只等 500 毫秒，避免啟動時的輪詢被拖慢。
        .timeout_connect(Some(std::time::Duration::from_millis(500)))
        .http_status_as_error(false)
        .proxy(None)
        .build()
        .into();
    let mut request = agent.get(url);
    if let Some(key) = key {
        request = request.header("Authorization", format!("Bearer {key}"));
    }
    let mut resp = match request.call() {
        Ok(r) => r,
        // 不帶底層錯誤文字以外的任何請求資訊；ureq 的錯誤本身不含標頭值。
        Err(e) => {
            return Err(format!(
                "{}{e}",
                pick("無法連線到 Basalt: ", "Cannot connect to Basalt: ")
            ))
        }
    };
    let status = resp.status().as_u16();
    let body = resp
        .body_mut()
        .read_to_string()
        .map_err(|e| {
            format!(
                "{}{e}",
                pick("讀取回應失敗: ", "Failed to read the response: ")
            )
        })?;
    Ok((status, body))
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    /// 起一個只回固定狀態行的小伺服器（回答一個請求就結束），回它的 base 位址。
    /// 狀態行寫成 `HTTP/1.1 <code> ...`，讓 ureq 解析得出有意義的狀態碼。
    fn spawn_server(status_line: &str, body: &str) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let line = status_line.to_string();
        let body = body.to_string();
        std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut reader = BufReader::new(&stream);
                // 把整個請求讀完（含內文）再回，避免 RST 讓 ureq 連線報錯。
                let mut line_buf = String::new();
                loop {
                    line_buf.clear();
                    match reader.read_line(&mut line_buf) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {}
                    }
                    if line_buf.trim_end().is_empty() {
                        break;
                    }
                }
                let _ = write!(
                    stream,
                    "{line}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.flush();
            }
        });
        format!("http://{addr}")
    }

    /// 起一個記下收到哪些標頭、再回 200 空陣列的小伺服器。
    fn spawn_recording_server() -> (String, std::sync::mpsc::Receiver<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut reader = BufReader::new(&stream);
                let mut headers = Vec::new();
                let mut line = String::new();
                loop {
                    line.clear();
                    match reader.read_line(&mut line) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {}
                    }
                    let trimmed = line.trim_end();
                    if trimmed.is_empty() {
                        break;
                    }
                    headers.push(trimmed.to_string());
                }
                let _ = tx.send(headers);
                let body = "{\"data\": []}";
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.flush();
            }
        });
        (format!("http://{addr}"), rx)
    }

    // Step 1：失敗的測試。

    #[test]
    fn parse_models_reads_the_real_fixture() {
        // Task 1 存的真實 Basalt `/v1/models` 回應。
        let models = super::parse_models(include_str!("../tests/fixtures/models.json")).unwrap();
        let ids: Vec<&str> = models.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, vec!["qwen4", "flash-next", "flash-next-gsq"]);
        for m in &models {
            assert_eq!(m.status, "unloaded");
        }
    }

    #[test]
    fn parse_models_missing_status_is_unknown() {
        let json = r#"{"data": [{"id": "abc", "object": "model"}]}"#;
        let models = super::parse_models(json).unwrap();
        assert_eq!(models.len(), 1);
        assert_eq!(models[0].id, "abc");
        assert_eq!(models[0].status, "unknown");
    }

    #[test]
    fn parse_models_rejects_garbage() {
        assert!(super::parse_models("not json").is_err());
        assert!(super::parse_models("{}").is_err());
    }

    #[test]
    fn is_ready_true_on_200() {
        // 用真實的 /health fixture（含 `"loaded": false`）：只看 200 就該算就緒。
        let base = spawn_server(
            "HTTP/1.1 200 OK",
            include_str!("../tests/fixtures/health.json"),
        );
        assert!(super::is_ready(&base));
    }

    #[test]
    fn is_ready_false_on_503() {
        let base = spawn_server("HTTP/1.1 503 Service Unavailable", "");
        assert!(!super::is_ready(&base));
    }

    #[test]
    fn is_ready_false_when_nothing_listens() {
        // 先綁埠 0 拿一個空閒埠再放掉：連不上就是沒在聽。
        let probe = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = probe.local_addr().unwrap().port();
        drop(probe);
        let started = std::time::Instant::now();
        assert!(!super::is_ready(&format!("http://127.0.0.1:{port}")));
        // 被拒絕的連線不能拖到整體逾時（2 秒）：啟動時會一直輪詢。
        assert!(started.elapsed() < std::time::Duration::from_millis(1500), "太慢：{:?}", started.elapsed());
    }

    #[test]
    fn fetch_models_explains_a_401() {
        let base = spawn_server("HTTP/1.1 401 Unauthorized", "{}");
        let err = super::fetch_models(&base, None).unwrap_err();
        assert!(err.contains("API key"), "401 的訊息應提到 API key：{}", err);
        assert!(err.contains("401"), "{}", err);
    }

    #[test]
    fn fetch_models_sends_the_bearer_key() {
        let (base, rx) = spawn_recording_server();
        let models = super::fetch_models(&base, Some("secret-key")).unwrap();
        assert!(models.is_empty());
        let headers = rx.recv().unwrap();
        let auth = headers
            .iter()
            .find(|h| h.to_ascii_lowercase().starts_with("authorization:"))
            .expect("server 應收到 Authorization 標頭");
        // 標頭名稱大小寫不固定（HTTP 允許）；只比對值。
        let value = auth.split_once(':').map(|(_, v)| v.trim()).unwrap_or("");
        assert_eq!(value, "Bearer secret-key");
    }

    #[test]
    fn fetch_models_without_key_sends_no_authorization() {
        let (base, rx) = spawn_recording_server();
        let models = super::fetch_models(&base, None).unwrap();
        assert!(models.is_empty());
        let headers = rx.recv().unwrap();
        assert!(
            !headers
                .iter()
                .any(|h| h.to_ascii_lowercase().starts_with("authorization:")),
            "沒有 key 時不應送 Authorization 標頭"
        );
    }

    #[test]
    fn english_parse_models_errors_have_no_cjk() {
        use crate::i18n::{has_cjk, with_lang, Lang};
        with_lang(Lang::En, || {
            let err = super::parse_models("not json").unwrap_err();
            assert!(!has_cjk(&err), "英文錯誤含中文：{}", err);
            assert!(err.contains("parse"), "應含 parse：{}", err);
            let err = super::parse_models("{}").unwrap_err();
            assert!(!has_cjk(&err), "英文錯誤含中文：{}", err);
            assert!(err.contains("data"), "應含 data：{}", err);
        });
    }

    #[test]
    fn english_fetch_models_errors_have_no_cjk() {
        use crate::i18n::{has_cjk, with_lang, Lang};
        // 401：訊息應是英文、含 "API key" 與 401。
        let base = spawn_server("HTTP/1.1 401 Unauthorized", "{}");
        with_lang(Lang::En, || {
            let err = super::fetch_models(&base, None).unwrap_err();
            assert!(!has_cjk(&err), "英文錯誤含中文：{}", err);
            assert!(err.contains("API key"), "應含 API key：{}", err);
            assert!(err.contains("401"), "{}", err);
        });
        // 非 200 非 401：訊息應是英文、含狀態碼。
        let base = spawn_server("HTTP/1.1 500 Internal Server Error", "");
        with_lang(Lang::En, || {
            let err = super::fetch_models(&base, None).unwrap_err();
            assert!(!has_cjk(&err), "英文錯誤含中文：{}", err);
            assert!(err.contains("500"), "應含 500：{}", err);
        });
        // 連不上：訊息應是英文、含 "connect"，且不透漏底層錯誤以外資訊。
        let probe = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = probe.local_addr().unwrap().port();
        drop(probe);
        with_lang(Lang::En, || {
            let err = super::fetch_models(&format!("http://127.0.0.1:{port}"), None).unwrap_err();
            assert!(!has_cjk(&err), "英文錯誤含中文：{}", err);
            assert!(err.contains("connect"), "應含 connect：{}", err);
        });
    }
}