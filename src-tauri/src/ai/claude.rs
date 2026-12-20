//! Claude：官方 anthropic Rust SDK，流式输出。

use super::{AiEvent, Outcome, Provider, Request, Result};
use anthropic::{
    Client,
    types::beta::messages::{
        BetaContentBlockStartEventContentBlock, BetaEffortLevel, BetaFallbacksParam, BetaMessageParam,
        BetaMessageStreamEvent, BetaOutputConfig, BetaStopReason, MessageCreateParams,
    },
};

/// 这些模型支持服务端备用模型：被安全策略拒绝时自动换模型重试。
fn supports_fallback(model: &str) -> bool {
    ["claude-opus-5-5", "claude-sonnet-5-5", "claude-opus-5", "claude-fable-5-1", "claude-fable-5-2"].contains(&model)
}

fn effort(value: Option<&str>) -> Option<BetaEffortLevel> {
    Some(match value? {
        "low" => BetaEffortLevel::Low,
        "medium" => BetaEffortLevel::Medium,
        "high" => BetaEffortLevel::High,
        "xhigh" => BetaEffortLevel::XHigh,
        "max" => BetaEffortLevel::Max,
        _ => return None,
    })
}

fn friendly(status: Option<u16>, message: String) -> String {
    match status {
        Some(401) => "Claude 拒绝了这个 API Key，请检查是否填对".into(),
        Some(403) => "这个 API Key 没有权限使用该模型".into(),
        Some(404) => "找不到这个模型，请检查模型名称".into(),
        Some(429) => "请求太频繁或额度不足，请稍后再试".into(),
        Some(529) | Some(503) => "Claude 服务繁忙，请稍后再试".into(),
        _ => format!("调用 Claude 失败：{message}"),
    }
}

pub async fn stream(
    provider: &Provider,
    key: Option<String>,
    request: &Request,
    emit: &mut (dyn FnMut(AiEvent) + Send),
) -> Result<Outcome> {
    let builder = Client::builder()
        .api_key(key.unwrap_or_default())
        .base_url(provider.base_url.trim().trim_end_matches('/'))
        .max_retries(2);
    // The SDK's own client needs native TLS, which the phone build leaves out.
    #[cfg(target_os = "android")]
    let builder = builder.http_client(
        super::http::builder()
            .connect_timeout(std::time::Duration::from_secs(15))
            .read_timeout(std::time::Duration::from_secs(180))
            .build()
            .map_err(|error| format!("无法创建网络连接：{error}"))?,
    );
    let client = builder
        .build()
        .map_err(|error| format!("Claude 配置有误：{error}"))?;
    let model = provider.model.trim();
    let mut params = MessageCreateParams::new(model, [BetaMessageParam::user(request.user.clone())], i64::from(request.max_tokens))
        .system(request.system.clone());
    if let Some(level) = effort(provider.effort.as_deref()) {
        params = params.output_config(BetaOutputConfig::new().effort(level));
    }
    if supports_fallback(model) {
        params = params.add_beta("server-side-fallback-2026-07-01").fallbacks(BetaFallbacksParam::Default);
    }
    let mut stream = client
        .beta()
        .messages()
        .create_stream(params)
        .accumulate()
        .await
        .map_err(|error| friendly(error.status().map(|status| status.as_u16()), error.to_string()))?;
    let mut text = String::new();
    while let Some(event) = stream.try_next().await.map_err(|error| format!("Claude 连接中断：{error}"))? {
        if let Some(delta) = event.text_delta() {
            text.push_str(delta);
            emit(AiEvent::Delta { text: delta.to_owned() });
        } else if let BetaMessageStreamEvent::ContentBlockStart(start) = &event {
            match start.content_block {
                // 换成备用模型后，之前收到的半截文字作废。
                BetaContentBlockStartEventContentBlock::Fallback(_) => {
                    text.clear();
                    emit(AiEvent::Reset);
                }
                BetaContentBlockStartEventContentBlock::Thinking(_)
                | BetaContentBlockStartEventContentBlock::RedactedThinking(_) => emit(AiEvent::Thinking),
                _ => {}
            }
        }
    }
    let message = stream.final_message().await.map_err(|error| format!("Claude 连接中断：{error}"))?;
    if message.stop_reason == Some(BetaStopReason::Refusal) {
        return Err("模型按安全策略拒绝了这次请求".into());
    }
    Ok(Outcome {
        text,
        input_tokens: u64::try_from(message.usage.input_tokens).unwrap_or_default()
            + message.usage.cache_read_input_tokens.and_then(|n| u64::try_from(n).ok()).unwrap_or_default()
            + message.usage.cache_creation_input_tokens.and_then(|n| u64::try_from(n).ok()).unwrap_or_default(),
        output_tokens: u64::try_from(message.usage.output_tokens).unwrap_or_default(),
        truncated: message.stop_reason == Some(BetaStopReason::MaxTokens),
        model: message.model.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fallback_only_for_supported_models() {
        assert!(supports_fallback("claude-opus-5-5"));
        assert!(supports_fallback("claude-sonnet-5-5"));
        assert!(!supports_fallback("claude-haiku-5-5"));
        assert!(!supports_fallback("claude-opus-4-8"));
    }

    #[test]
    fn effort_levels_map_and_unknown_is_skipped() {
        assert!(matches!(effort(Some("low")), Some(BetaEffortLevel::Low)));
        assert!(effort(Some("")).is_none());
        assert!(effort(None).is_none());
    }
}
