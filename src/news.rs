//! 新模型偵測：問 Hugging Face 上作者有哪些模型、哪些檔案是新加的或重傳的。不依賴 Tauri；
//! 網路由呼叫端傳进来的 `get` 負責（[`crate::net::get_text`]）。

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::i18n::pick;

/// 作者（ jesdga ）的模型清單，一次抓完。
pub const LIST_URL: &str = "https://huggingface.co/api/models?author=jesdga&full=true&limit=200";

/// 上次看過的世界，存在 settings_dir 的 news.json。repo → 檔名 → 內容 id。
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct Snapshot {
    pub repos: BTreeSet<String>,
    pub files: BTreeMap<String, BTreeMap<String, String>>,
}

/// 一個檔的動靜。`updated == false` 表示新檔；`true` 表示重傳（同檔名、內容 id 不同）。
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct FileNews {
    pub repo: String,
    pub file: String,
    pub updated: bool,
}

/// 一次檢查的新鮮事。
#[derive(Serialize, Clone, Debug, PartialEq, Default)]
pub struct News {
    pub new_repos: Vec<String>,
    pub files: Vec<FileNews>,
}

impl News {
    pub fn is_empty(&self) -> bool {
        self.new_repos.is_empty() && self.files.is_empty()
    }
}

/// 清單裡的一個 repo。`files` 只收 `.basalt` 檔。
#[derive(Clone, Debug, PartialEq)]
pub struct Repo {
    pub id: String,
    pub files: Vec<String>,
}

/// `{repo}` 在 main 分支的檔案樹。
pub fn tree_url(repo: &str) -> String {
    format!("https://huggingface.co/api/models/{repo}/tree/main")
}

fn parse_fail(text: &str) -> String {
    format!(
        "{}{text}",
        pick("無法解析 Hugging Face 回應: ", "Failed to parse the Hugging Face response: ")
    )
}

/// 清單 JSON：頂層是陣列，每項取 `id` 與 `siblings[].rfilename`（只留 `.basalt`）。
pub fn parse_repos(json: &str) -> Result<Vec<Repo>, String> {
    let data: Vec<serde_json::Value> = serde_json::from_str(json).map_err(|e| parse_fail(&e.to_string()))?;
    let mut repos = Vec::new();
    for item in data {
        let Some(id) = item.get("id").and_then(|v| v.as_str()) else {
            continue;
        };
        let mut files = Vec::new();
        if let Some(siblings) = item.get("siblings").and_then(|s| s.as_array()) {
            for sibling in siblings {
                if let Some(name) = sibling.get("rfilename").and_then(|v| v.as_str()) {
                    if name.ends_with(".basalt") {
                        files.push(name.to_string());
                    }
                }
            }
        }
        repos.push(Repo { id: id.to_string(), files });
    }
    Ok(repos)
}

/// 樹的 JSON：陣列，只收 `type == "file"` 且檔名以 `.basalt` 結尾的；值取 `lfs.oid`，
/// 沒有就取 `oid`。回檔名 → 內容 id。
pub fn parse_tree(json: &str) -> Result<BTreeMap<String, String>, String> {
    let data: Vec<serde_json::Value> = serde_json::from_str(json).map_err(|e| parse_fail(&e.to_string()))?;
    let mut files = BTreeMap::new();
    for item in data {
        if item.get("type").and_then(|v| v.as_str()) != Some("file") {
            continue;
        }
        let Some(path) = item.get("path").and_then(|v| v.as_str()) else {
            continue;
        };
        if !path.ends_with(".basalt") {
            continue;
        }
        let oid = item
            .get("lfs")
            .and_then(|lfs| lfs.get("oid"))
            .and_then(|v| v.as_str())
            .or_else(|| item.get("oid").and_then(|v| v.as_str()));
        if let Some(oid) = oid {
            files.insert(path.to_string(), oid.to_string());
        }
    }
    Ok(files)
}

/// Basalt 設定檔（`basalt_config.json`）的 `models[].model`，取檔名部分（`/` 與 `\` 都算分隔）。
/// 壞 JSON 回空。
pub fn config_model_files(config_json: &str) -> Vec<String> {
    let Ok(parsed) = serde_json::from_str::<serde_json::Value>(config_json) else {
        return Vec::new();
    };
    let mut names = Vec::new();
    let Some(models) = parsed.get("models").and_then(|m| m.as_array()) else {
        return names;
    };
    for item in models {
        let Some(path) = item.get("model").and_then(|v| v.as_str()) else {
            continue;
        };
        let name = path
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(path);
        if !name.is_empty() {
            names.push(name.to_string());
        }
    }
    names
}

/// 在用（設定檔referencing）的 repo id：清單裡的 repo，其 `files` 與 `model_files` 有交集。
pub fn used_repos(repos: &[Repo], model_files: &[String]) -> Vec<String> {
    repos
        .iter()
        .filter(|repo| repo.files.iter().any(|f| model_files.iter().any(|m| f == m)))
        .map(|repo| repo.id.clone())
        .collect()
}

/// `now` 與 `seen` 的差異。`now.repos` 有而 `seen.repos` 沒有 → 新 repo。
/// `now.files` 的 repo 也在 `seen.files` 裡時：新檔名 → `updated == false`，
/// 同檔名 id 不同 → `updated == true`。`seen.files` 沒有那個 repo → 不報。
pub fn diff(seen: &Snapshot, now: &Snapshot) -> News {
    let mut news = News::default();
    for repo in now.repos.difference(&seen.repos) {
        news.new_repos.push(repo.clone());
    }
    for (repo, files) in &now.files {
        let Some(seen_files) = seen.files.get(repo) else {
            continue;
        };
        for (name, oid) in files {
            match seen_files.get(name) {
                None => news.files.push(FileNews {
                    repo: repo.clone(),
                    file: name.clone(),
                    updated: false,
                }),
                Some(old) if old != oid => news.files.push(FileNews {
                    repo: repo.clone(),
                    file: name.clone(),
                    updated: true,
                }),
                Some(_) => {}
            }
        }
    }
    news
}

fn load_seen(seen_path: &Path) -> Result<Snapshot, String> {
    let text = fs::read_to_string(seen_path).map_err(|e| {
        format!(
            "{}{}: {e}",
            pick("無法讀取 ", "Failed to read "),
            seen_path.display()
        )
    })?;
    serde_json::from_str(&text).map_err(|e| {
        format!(
            "{}{}: {e}",
            pick("無法解析 ", "Failed to parse "),
            seen_path.display()
        )
    })
}

/// 檢查新模型：抓 `LIST_URL` → `parse_repos` → `used_repos` → 每個 used repo 抓 `tree_url` →
/// 組成 `now`。`seen_path` 不存在或內容壞掉：把 `now` 存進去當基準，回空 `News`。
/// 否則 `news = diff(seen, now)`；若有 used repo 不在 `seen.files`（剛開始用），
/// 把它的檔案加進 seen 檔（其他部分不變），這樣下次才比得出差異。回 `(news, now)`。
/// 任何抓取或解析失敗回 `Err`，seen 檔不動。
pub fn check(
    config_json: &str,
    seen_path: &Path,
    get: &dyn Fn(&str) -> Result<String, String>,
) -> Result<(News, Snapshot), String> {
    let repos = parse_repos(&get(LIST_URL)?)?;
    let used = used_repos(&repos, &config_model_files(config_json));
    let mut now = Snapshot::default();
    for repo in &repos {
        now.repos.insert(repo.id.clone());
        if !used.iter().any(|id| id == &repo.id) {
            continue;
        }
        now.files.insert(repo.id.clone(), parse_tree(&get(&tree_url(&repo.id))?)?);
    }
    let mut seen = match load_seen(seen_path) {
        Ok(seen) => seen,
        // 沒有基準（第一次用、或檔案壞掉）：把 now 存進去當基準，不報任何事。
        Err(_) => {
            mark_seen(seen_path, &now)?;
            return Ok((News::default(), now));
        }
    };
    let news = diff(&seen, &now);
    // 剛開始用的 repo：把它的檔案加進 seen，下次才比得出差異。
    for (repo, files) in &now.files {
        if !seen.files.contains_key(repo) {
            seen.files.insert(repo.clone(), files.clone());
        }
    }
    mark_seen(seen_path, &seen)?;
    Ok((news, now))
}

/// 把 `now` 記進 seen 檔：`repos` 取聯集，`files` 用 `now` 的 repo 覆蓋同名項目、其餘保留，
/// 寫回（必要時建資料夾）。
pub fn mark_seen(seen_path: &Path, now: &Snapshot) -> Result<(), String> {
    let mut seen = match fs::read_to_string(seen_path) {
        Ok(text) => serde_json::from_str(&text).map_err(|e| {
            format!(
                "{}{}: {e}",
                pick("無法解析 ", "Failed to parse "),
                seen_path.display()
            )
        })?,
        Err(_) => Snapshot::default(),
    };
    seen.repos.extend(now.repos.iter().cloned());
    for (repo, files) in &now.files {
        seen.files.insert(repo.clone(), files.clone());
    }
    if let Some(parent) = seen_path.parent() {
        fs::create_dir_all(parent).map_err(|e| {
            format!(
                "{}{}: {e}",
                pick("無法建立資料夾 ", "Failed to create the folder "),
                parent.display()
            )
        })?;
    }
    let text = serde_json::to_string_pretty(&seen).map_err(|e| {
        format!(
            "{}{e}",
            pick("無法序列化_seen 資料: ", "Failed to serialize the seen data: ")
        )
    })?;
    fs::write(seen_path, text).map_err(|e| {
        format!(
            "{}{}: {e}",
            pick("無法寫入 ", "Failed to write "),
            seen_path.display()
        )
    })
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    /// 每次測試用自己的獨立資料夾，避免互相干擾。
    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "basalt-launcher-news-{}-{name}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// 清單 JSON：兩個 repo，一個有 .basalt、一個只有別的檔。
    fn list_json() -> String {
        r#"[
          {"id": "jesdga/alpha", "siblings": [{"rfilename": "a.basalt"}, {"rfilename": "readme.md"}]},
          {"id": "jesdga/beta", "siblings": [{"rfilename": "notes.txt"}]},
          {"id": "jesdga/gamma", "siblings": [{"rfilename": "g.basalt"}]}
        ]"#
            .to_string()
    }

    /// alpha 的樹：a.basalt（有 lfs.oid）、b.basalt（只有 oid）、资料夾跟非 .basalt 檔。
    fn alpha_tree_json() -> String {
        r#"[
          {"type": "directory", "path": "sub"},
          {"type": "file", "path": "a.basalt", "oid": "old-oid",
           "lfs": {"oid": "new-oid", "size": 10}},
          {"type": "file", "path": "b.basalt", "oid": "plain-oid"},
          {"type": "file", "path": "readme.md", "oid": "x"}
        ]"#
            .to_string()
    }

    fn gamma_tree_json() -> String {
        r#"[{"type": "file", "path": "g.basalt", "lfs": {"oid": "g-oid"}}]"#.to_string()
    }

    /// 只有 alpha 與 beta 的清單（沒有 gamma，gamma 之後才出現才算「新 repo」）。
    fn list_without_gamma_json() -> String {
        r#"[
          {"id": "jesdga/alpha", "siblings": [{"rfilename": "a.basalt"}, {"rfilename": "readme.md"}]},
          {"id": "jesdga/beta", "siblings": [{"rfilename": "notes.txt"}]}
        ]"#
            .to_string()
    }

    /// alpha 的 siblings 多一個 c.basalt（新檔）。
    fn list_with_new_file_json() -> String {
        list_json().replace(
            r#"{"rfilename": "a.basalt"}"#,
            r#"{"rfilename": "a.basalt"}, {"rfilename": "c.basalt"}"#,
        )
    }

    /// 設定檔只用 alpha（先建立基準）。
    const ALPHA_ONLY_CONFIG: &str = r#"{"models": [{"model": "a.basalt"}]}"#;

    /// 依 URL 回假 JSON 的 `get`。
    fn fake_get(list: String, trees: Vec<(&'static str, String)>) -> impl Fn(&str) -> Result<String, String> {
        move |url: &str| -> Result<String, String> {
            if url == LIST_URL {
                return Ok(list.clone());
            }
            for (repo, json) in &trees {
                if url == tree_url(repo) {
                    return Ok(json.clone());
                }
            }
            Err(format!("no fake for {url}"))
        }
    }

    const CONFIG: &str = r#"{"models": [{"model": "C:\\models\\a.basalt"}, {"model": "/home/x/g.basalt"}]}"#;

    #[test]
    fn parses_repos_and_tree() {
        let repos = super::parse_repos(&list_json()).unwrap();
        assert_eq!(
            repos,
            vec![
                Repo { id: "jesdga/alpha".into(), files: vec!["a.basalt".into()] },
                Repo { id: "jesdga/beta".into(), files: vec![] },
                Repo { id: "jesdga/gamma".into(), files: vec!["g.basalt".into()] },
            ]
        );
        let tree = super::parse_tree(&alpha_tree_json()).unwrap();
        // lfs.oid 優先、沒 lfs 用 oid、非 .basalt 不收。
        let expected: BTreeMap<String, String> = [
            ("a.basalt".to_string(), "new-oid".to_string()),
            ("b.basalt".to_string(), "plain-oid".to_string()),
        ]
        .into_iter()
        .collect();
        assert_eq!(tree, expected);
        assert!(super::parse_repos("not json").is_err());
        assert!(super::parse_tree("{}").is_err());
    }

    #[test]
    fn model_files_come_from_the_config() {
        // / 與 \ 都算分隔，只取檔名部分；壞 JSON 回空。
        let files = super::config_model_files(CONFIG);
        assert_eq!(files, vec!["a.basalt".to_string(), "g.basalt".to_string()]);
        assert!(super::config_model_files("not json").is_empty());
        assert!(super::config_model_files("{}").is_empty());
        // 有交集的 repo 才算在用。
        let repos = super::parse_repos(&list_json()).unwrap();
        assert_eq!(
            super::used_repos(&repos, &files),
            vec!["jesdga/alpha".to_string(), "jesdga/gamma".to_string()]
        );
        assert!(super::used_repos(&repos, &[]).is_empty());
    }

    #[test]
    fn first_check_is_a_silent_baseline() {
        let dir = temp_dir("baseline");
        let seen = dir.join("news.json");
        let get = fake_get(list_json(), vec![("jesdga/alpha", alpha_tree_json()), ("jesdga/gamma", gamma_tree_json())]);
        let (news, now) = super::check(CONFIG, &seen, &get).unwrap();
        // 第一次檢查不可以把所有模型都當成「新的」。
        assert!(news.is_empty());
        assert_eq!(
            now.repos,
            BTreeSet::from([
                "jesdga/alpha".to_string(),
                "jesdga/beta".to_string(),
                "jesdga/gamma".to_string()
            ])
        );
        // now 已存進 seen 檔當基準。
        let saved = super::load_seen(&seen).unwrap();
        assert_eq!(saved, now);
    }

    #[test]
    fn new_repo_new_file_and_reupload_are_reported() {
        let dir = temp_dir("report");
        let seen = dir.join("news.json");
        // 基準：清單裡沒有 gamma，設定檔只用 alpha。
        let get = fake_get(list_without_gamma_json(), vec![("jesdga/alpha", alpha_tree_json())]);
        let (news, _) = super::check(ALPHA_ONLY_CONFIG, &seen, &get).unwrap();
        assert!(news.is_empty());
        // 第二輪：alpha 多了 c.basalt、a.basalt 重傳，gamma 整個是新 repo。
        let tree2 = alpha_tree_json().replace(
            r#""lfs": {"oid": "new-oid", "size": 10}"#,
            r#""lfs": {"oid": "brand-new-oid", "size": 10}"#,
        ).replace(
            r#"{"type": "file", "path": "readme.md""#,
            r#"{"type": "file", "path": "c.basalt", "oid": "c-oid"}, {"type": "file", "path": "readme.md""#,
        );
        let get2 = fake_get(
            list_with_new_file_json(),
            vec![("jesdga/alpha", tree2), ("jesdga/gamma", gamma_tree_json())],
        );
        let (news, _) = super::check(CONFIG, &seen, &get2).unwrap();
        assert!(!news.is_empty());
        assert_eq!(news.new_repos, vec!["jesdga/gamma".to_string()]);
        assert_eq!(
            news.files,
            vec![
                FileNews { repo: "jesdga/alpha".into(), file: "a.basalt".into(), updated: true },
                FileNews { repo: "jesdga/alpha".into(), file: "c.basalt".into(), updated: false },
            ]
        );
    }

    #[test]
    fn mark_seen_silences_them() {
        let dir = temp_dir("silence");
        let seen = dir.join("news.json");
        let get = fake_get(list_json(), vec![("jesdga/alpha", alpha_tree_json()), ("jesdga/gamma", gamma_tree_json())]);
        let (news, _) = super::check(CONFIG, &seen, &get).unwrap();
        assert!(news.is_empty());
        // 同一份世界再檢查一次：什麼都沒有。
        let (news, _) = super::check(CONFIG, &seen, &get).unwrap();
        assert!(news.is_empty(), "{:?}", news);
        // mark_seen 的聯集與覆蓋：repos 取聯集、files 同名覆蓋、其餘保留。
        let mut merged = super::load_seen(&seen).unwrap();
        let mut overwritten = BTreeMap::new();
        overwritten.insert("a.basalt".to_string(), "overwritten-oid".to_string());
        let extra = Snapshot {
            repos: BTreeSet::from(["other/repo".to_string()]),
            files: {
                let mut m = BTreeMap::new();
                m.insert("jesdga/alpha".to_string(), overwritten);
                m.insert("other/repo".to_string(), BTreeMap::new());
                m
            },
        };
        super::mark_seen(&seen, &extra).unwrap();
        merged.repos.extend(extra.repos.iter().cloned());
        merged.files.insert("jesdga/alpha".to_string(), extra.files["jesdga/alpha"].clone());
        merged.files.insert("other/repo".to_string(), BTreeMap::new());
        assert_eq!(super::load_seen(&seen).unwrap(), merged);
        assert_eq!(merged.files["jesdga/alpha"]["a.basalt"], "overwritten-oid");
    }

    #[test]
    fn newly_used_repo_is_not_reported() {
        let dir = temp_dir("newly-used");
        let seen = dir.join("news.json");
        // 基準：設定檔只用 alpha。
        let get = fake_get(list_json(), vec![("jesdga/alpha", alpha_tree_json())]);
        let (news, _) = super::check(ALPHA_ONLY_CONFIG, &seen, &get).unwrap();
        assert!(news.is_empty());
        // 之後開始用 gamma（它的 repo 之前不在 seen.files）：不報，只默默加進 seen。
        let get2 = fake_get(list_json(), vec![("jesdga/alpha", alpha_tree_json()), ("jesdga/gamma", gamma_tree_json())]);
        let (news, _) = super::check(CONFIG, &seen, &get2).unwrap();
        assert!(news.is_empty(), "{:?}", news);
        // seen 裡现在有 gamma 的檔，下次重傳才報得出來。
        let saved = super::load_seen(&seen).unwrap();
        assert!(saved.files.contains_key("jesdga/gamma"));
    }

    #[test]
    fn failed_fetch_leaves_the_seen_file_alone() {
        let dir = temp_dir("failed-fetch");
        let seen = dir.join("news.json");
        let get = fake_get(list_json(), vec![("jesdga/alpha", alpha_tree_json())]);
        super::check(ALPHA_ONLY_CONFIG, &seen, &get).unwrap();
        let before = fs::read_to_string(&seen).unwrap();
        // 抓取失敗：回 Err，seen 檔原封不動。
        let failing = |_: &str| -> Result<String, String> { Err("offline".to_string()) };
        let err = super::check(CONFIG, &seen, &failing).unwrap_err();
        assert!(err.contains("offline"));
        assert_eq!(fs::read_to_string(&seen).unwrap(), before);
        // 解析失敗也一樣。
        let bad = |_: &str| -> Result<String, String> { Ok("not json".to_string()) };
        assert!(super::check(CONFIG, &seen, &bad).is_err());
        assert_eq!(fs::read_to_string(&seen).unwrap(), before);
    }

    #[test]
    fn english_errors_have_no_cjk() {
        use crate::i18n::{has_cjk, with_lang, Lang};
        with_lang(Lang::En, || {
            let err = super::parse_repos("not json").unwrap_err();
            assert!(!has_cjk(&err), "英文錯誤含中文：{}", err);
            let err = super::parse_tree("not json").unwrap_err();
            assert!(!has_cjk(&err), "英文錯誤含中文：{}", err);
            let dir = temp_dir("cjk");
            let err = super::load_seen(&dir.join("missing.json")).unwrap_err();
            assert!(!has_cjk(&err), "英文錯誤含中文：{}", err);
            let seen = dir.join("news.json");
            fs::write(&seen, "not json").unwrap();
            let err = super::load_seen(&seen).unwrap_err();
            assert!(!has_cjk(&err), "英文錯誤含中文：{}", err);
            // mark_seen 寫不進（資料夾名稱是檔案）也要是英文。
            let file_as_dir = dir.join("file.txt");
            fs::write(&file_as_dir, "x").unwrap();
            let now = Snapshot::default();
            let err = super::mark_seen(&file_as_dir.join("sub").join("news.json"), &now).unwrap_err();
            assert!(!has_cjk(&err), "英文錯誤含中文：{}", err);
        });
    }
}