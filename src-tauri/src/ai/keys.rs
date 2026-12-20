//! API Key 存在系统凭据管理器（Windows 凭据管理器 / macOS 钥匙串），按提供方 id 一条。

use super::{Provider, Result};

const SERVICE: &str = "logseq-first-ai";

fn entry(provider_id: &str) -> Result<keyring::Entry> {
    let id = provider_id.trim();
    if id.is_empty() || id.len() > 64 || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return Err("提供方 id 不合法".into());
    }
    keyring::Entry::new(SERVICE, id).map_err(|error| format!("无法打开凭据管理器：{error}"))
}

pub fn set(provider_id: &str, key: &str) -> Result<()> {
    let entry = entry(provider_id)?;
    if key.is_empty() {
        return match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(error) => Err(format!("无法清除 Key：{error}")),
        };
    }
    entry.set_password(key).map_err(|error| format!("无法保存 Key：{error}"))
}

fn stored(provider_id: &str) -> Result<Option<String>> {
    match entry(provider_id)?.get_password() {
        Ok(key) if !key.trim().is_empty() => Ok(Some(key)),
        Ok(_) | Err(keyring::Error::NoEntry) => Ok(None),
        Err(error) => Err(format!("无法读取 Key：{error}")),
    }
}

/// 读取 Key。Claude 没存时退回环境变量 ANTHROPIC_API_KEY；本机地址的服务可以没有 Key。
pub fn get(provider: &Provider) -> Result<Option<String>> {
    if let Some(key) = stored(&provider.id)? {
        return Ok(Some(key));
    }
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
