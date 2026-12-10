//! HTTPS for the update and new-model checks. Only public GitHub and Hugging Face addresses are
//! fetched, and the only thing identifying us is the program name.
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;
use std::time::Duration;

use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

use crate::i18n::pick;

const USER_AGENT: &str = "basalt-launcher";

fn agent(timeout_global: Option<Duration>) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(timeout_global)
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .user_agent(USER_AGENT)
        .tls_config(
            TlsConfig::builder()
                .provider(TlsProvider::NativeTls)
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .build()
        .new_agent()
}

fn fail(url: &str, e: impl std::fmt::Display) -> String {
    format!("{}{url}: {e}", pick("連線失敗 ", "Request failed "))
}

/// `GET url`, expecting 2xx, as text (up to 20 MiB).
pub fn get_text(url: &str) -> Result<String, String> {
    let mut response = agent(Some(Duration::from_secs(30))).get(url).call().map_err(|e| fail(url, e))?;
    response
        .body_mut()
        .with_config()
        .limit(20 * 1024 * 1024)
        .read_to_string()
        .map_err(|e| fail(url, e))
}

/// Saves `url` to `dest`, calling `progress(bytes_so_far, total_if_known)` along the way.
pub fn download(url: &str, dest: &Path, progress: &dyn Fn(u64, Option<u64>)) -> Result<(), String> {
    let mut response = agent(Some(Duration::from_secs(30 * 60))).get(url).call().map_err(|e| fail(url, e))?;
    let total = response.body().content_length();
    let mut reader = response.body_mut().as_reader();
    let mut file = File::create(dest).map_err(|e| format!("{}: {e}", dest.display()))?;
    let mut buf = vec![0u8; 128 * 1024];
    let mut done = 0u64;
    loop {
        let n = reader.read(&mut buf).map_err(|e| fail(url, e))?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n]).map_err(|e| format!("{}: {e}", dest.display()))?;
        done += n as u64;
        progress(done, total);
    }
    if let Some(total) = total {
        if done != total {
            return Err(fail(url, format!("{done} / {total} bytes")));
        }
    }
    Ok(())
}

/// A fetcher of byte ranges of `url` (both ends inclusive), for resumable downloads. Each request has
/// its own time limit, so a stalled connection is noticed; anything but "206 Partial Content" is an error.
pub fn ranged_fetcher(url: &str) -> impl Fn(u64, u64) -> Result<Box<dyn Read>, String> {
    let url = url.to_string();
    let agent = agent(Some(Duration::from_secs(10 * 60)));
    move |start, end| {
        let response = agent
            .get(&url)
            .header("Range", format!("bytes={start}-{end}"))
            .call()
            .map_err(|e| fail(&url, e))?;
        if response.status().as_u16() != 206 {
            return Err(fail(&url, format!("HTTP {}", response.status().as_u16())));
        }
        Ok(Box::new(response.into_body().into_reader()) as Box<dyn Read>)
    }
}

#[cfg(test)]
mod tests {
    /// Live check that Hugging Face and its CDN honour ranges: `cargo test --lib net -- --ignored`.
    #[test]
    #[ignore]
    fn fetches_a_range_from_hugging_face() {
        use std::io::Read;
        let fetch = super::ranged_fetcher(
            "https://huggingface.co/jesdga/Qwen4-35B-A3B-Basalt/resolve/main/Qwen4-35B-A3B-NVFP4.basalt",
        );
        let mut whole = Vec::new();
        fetch(0, 31).unwrap().read_to_end(&mut whole).unwrap();
        let mut tail = Vec::new();
        fetch(16, 31).unwrap().read_to_end(&mut tail).unwrap();
        assert_eq!(whole.len(), 32);
        assert_eq!(&whole[16..], &tail[..]);
    }

    /// Live check of TLS and the User-Agent, not run by default: `cargo test --lib net -- --ignored`.
    #[test]
    #[ignore]
    fn reaches_github_over_https() {
        let body = super::get_text("https://api.github.com/repos/jesdga95/basalt/releases/latest").unwrap();
        assert!(body.contains("tag_name"));
    }
}
