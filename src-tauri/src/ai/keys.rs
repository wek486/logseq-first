//! API Key：电脑存在系统凭据管理器（Windows 凭据管理器 / macOS 钥匙串），按提供方 id 一条。
//! 手机存在应用私有目录的 ai-keys.json（应用已关闭系统备份），和设备私钥同一保护级别，没进 Keystore。

use super::{Provider, Result};

fn check(provider_id: &str) -> Result<&str> {
    let id = provider_id.trim();
    if id.is_empty() || id.len() > 64 || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return Err("提供方 id 不合法".into());
    }
    Ok(id)
}

#[cfg(desktop)]
mod store {
    use super::Result;
    const SERVICE: &str = "logseq-first-ai";

    fn entry(id: &str) -> Result<keyring::Entry> {
        keyring::Entry::new(SERVICE, id).map_err(|error| format!("无法打开凭据管理器：{error}"))
    }
    pub fn set(id: &str, key: &str) -> Result<()> {
        let entry = entry(id)?;
        if key.is_empty() {
            return match entry.delete_credential() {
                Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
                Err(error) => Err(format!("无法清除 Key：{error}")),
            };
        }
        entry.set_password(key).map_err(|error| format!("无法保存 Key：{error}"))
    }
    pub fn get(id: &str) -> Result<Option<String>> {
        match entry(id)?.get_password() {
            Ok(key) if !key.trim().is_empty() => Ok(Some(key)),
            Ok(_) | Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => Err(format!("无法读取 Key：{error}")),
        }
    }
}

#[cfg(not(desktop))]
mod store {
    use super::Result;
    use std::{
        collections::BTreeMap,
        path::{Path, PathBuf},
        sync::{Mutex, OnceLock},
    };
    static FILE: OnceLock<PathBuf> = OnceLock::new();
    static LOCK: Mutex<()> = Mutex::new(());

    pub fn init(directory: &Path) {
        let _ = FILE.set(directory.join("ai-keys.json"));
    }
    fn path() -> Result<&'static PathBuf> {
        FILE.get().ok_or_else(|| "Key 存储还没有准备好".into())
    }
    fn read(path: &Path) -> Result<BTreeMap<String, String>> {
        match std::fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|_| "Key 文件已损坏，请重新填写".into()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
            Err(error) => Err(format!("无法读取 Key：{error}")),
        }
    }
    pub fn set(id: &str, key: &str) -> Result<()> {
        let path = path()?;
        let _guard = LOCK.lock().map_err(|_| "无法保存 Key")?;
        let mut keys = read(path).unwrap_or_default();
        if key.is_empty() {
            keys.remove(id);
        } else {
            keys.insert(id.to_owned(), key.to_owned());
        }
        let part = path.with_extension("part");
        let bytes = serde_json::to_vec(&keys).map_err(|error| error.to_string())?;
        std::fs::write(&part, bytes).and_then(|()| std::fs::rename(&part, path)).map_err(|error| format!("无法保存 Key：{error}"))
    }
    pub fn get(id: &str) -> Result<Option<String>> {
        let _guard = LOCK.lock().map_err(|_| "无法读取 Key")?;
        Ok(read(path()?)?.remove(id).filter(|key| !key.trim().is_empty()))
    }
}

#[cfg(not(desktop))]
pub fn init(directory: &std::path::Path) {
    store::init(directory)
}

pub fn set(provider_id: &str, key: &str) -> Result<()> {
    store::set(check(provider_id)?, key)
}

/// 读取 Key。电脑上 Claude 没存时退回环境变量 ANTHROPIC_API_KEY；本机地址的服务可以没有 Key。
pub fn get(provider: &Provider) -> Result<Option<String>> {
    if let Some(key) = store::get(check(&provider.id)?)? {
        return Ok(Some(key));
    }
    #[cfg(desktop)]
    if provider.kind == "anthropic"
        && let Ok(key) = std::env::var("ANTHROPIC_API_KEY")
        && !key.trim().is_empty()
    {
        return Ok(Some(key));
    }
    if is_local(&provider.base_url) {
        return Ok(None);
    }
    Err("还没有保存这个提供方的 API Key，请到 AI 设置里填写".into())
}

pub fn exists(provider: &Provider) -> bool {
    matches!(get(provider), Ok(Some(_)))
}

pub fn is_local(url: &str) -> bool {
    let url = url.trim();
    url.starts_with("http://localhost") || url.starts_with("http://127.0.0.1")
}
