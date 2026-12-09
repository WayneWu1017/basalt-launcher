use std::os::windows::process::CommandExt;
use std::process::Command;

/// CREATE_NO_WINDOW：執行外部指令時不閃出主控台視窗。
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// 解析 `nvidia-smi --query-gpu=memory.used --format=csv,noheader,nounits`
/// 的輸出：每行一個數字（MiB），多張卡加總。任何一行不是數字就回 `None`，
/// 完全沒有輸出也回 `None`。
pub fn parse_used_mib(csv: &str) -> Option<u64> {
    let mut total: u64 = 0;
    let mut lines = 0;
    for line in csv.lines() {
        let value = line.trim();
        if value.is_empty() {
            continue;
        }
        total += value.parse::<u64>().ok()?;
        lines += 1;
    }
    if lines == 0 {
        None
    } else {
        Some(total)
    }
}

/// 讀目前所有 NVIDIA GPU 已用的 VRAM（MiB）總和。
/// 找不到 `nvidia-smi`（例如沒有 NVIDIA 顯卡或驅動）回 `None`，不 panic。
pub fn used_mib() -> Option<u64> {
    let output = Command::new("nvidia-smi")
        .arg("--query-gpu=memory.used")
        .arg("--format=csv,noheader,nounits")
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    parse_used_mib(&String::from_utf8_lossy(&output.stdout))
}

#[cfg(test)]
mod tests {
    #[test]
    fn vram_parses_one_and_many_gpus() {
        assert_eq!(super::parse_used_mib("875\n"), Some(875));
        assert_eq!(super::parse_used_mib("875\n100\n"), Some(975));
    }

    #[test]
    fn vram_garbage_is_none() {
        assert_eq!(super::parse_used_mib(""), None);
        assert_eq!(super::parse_used_mib("N/A\n"), None);
        assert_eq!(super::parse_used_mib("[No permissions]\n"), None);
    }
}