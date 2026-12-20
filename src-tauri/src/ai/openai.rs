//! OpenAI 兼容的 Chat Completions（GPT、DeepSeek、通义、本地模型等），用 reqwest 自己解析 SSE。

use super::{AiEvent, Outcome, Provider, Request, Result};
use futures_util::StreamExt;
use serde_json::{Value, json};
use std::time::Duration;

/// 把字节流切成 SSE 的 `data:` 内容。跨包的半行先留在缓冲区里。
#[derive(Default)]
pub struct SseLines {
    buffer: Vec<u8>,
}

impl SseLines {
    pub fn push(&mut self, bytes: &[u8]) -> Vec<String> {
        self.buffer.extend_from_slice(bytes);
        let mut out = Vec::new();
        while let Some(end) = self.buffer.iter().position(|byte| *byte == b'\n') {
            let line: Vec<u8> = self.buffer.drain(..=end).collect();
            let line = String::from_utf8_lossy(&line);
            let line = line.trim_end_matches(['\r', '\n']);
            if let Some(data) = line.strip_prefix("data:") {
                out.push(data.trim_start().to_owned());
            }
        }
        out
    }

    /// 流结束时缓冲区里可能还有最后一行没有换行符。
    pub fn finish(&mut self) -> Vec<String> {
        if self.buffer.is_empty() {
            return Vec::new();
        }
        self.buffer.push(b'\n');
        self.push(&[])
    }
}

/// 累积流式结果。
#[derive(Default, Debug)]
pub struct Accumulator {
    pub text: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub finish: Option<String>,
    pub model: String,
    pub done: bool,
    thinking: bool,
}

impl Accumulator {
    /// 处理一条 `data:` 内容，返回要发给前端的事件。不认识的字段直接忽略。
    pub fn apply(&mut self, data: &str) -> Result<Vec<AiEvent>> {
        let data = data.trim();
        if data.is_empty() {
            return Ok(Vec::new());
        }
        if data == "[DONE]" {
            self.done = true;
            return Ok(Vec::new());
        }
        let chunk: Value = serde_json::from_str(data).map_err(|_| "模型返回了无法解析的数据".to_string())?;
        if let Some(error) = chunk.get("error") {
            return Err(format!("模型返回错误：{}", error_message(error)));
        }
        if let Some(model) = chunk.get("model").and_then(Value::as_str)
            && self.model.is_empty()
        {
            self.model = model.to_owned();
        }
        if let Some(usage) = chunk.get("usage").filter(|usage| usage.is_object()) {
            self.input_tokens = usage.get("prompt_tokens").and_then(Value::as_u64).unwrap_or(self.input_tokens);
            self.output_tokens = usage.get("completion_tokens").and_then(Value::as_u64).unwrap_or(self.output_tokens);
        }
        let mut events = Vec::new();
        let Some(choice) = chunk.get("choices").and_then(Value::as_array).and_then(|choices| choices.first()) else {
            return Ok(events);
        };
        if let Some(delta) = choice.get("delta") {
            let reasoning = ["reasoning_content", "reasoning"]
                .iter()
                .any(|field| delta.get(field).and_then(Value::as_str).is_some_and(|text| !text.is_empty()));
            if reasoning && !self.thinking && self.text.is_empty() {
                self.thinking = true;
                events.push(AiEvent::Thinking);
            }
            if let Some(text) = delta.get("content").and_then(Value::as_str)
                && !text.is_empty()
            {
                self.text.push_str(text);
                events.push(AiEvent::Delta { text: text.to_owned() });
            }
        }
        if let Some(reason) = choice.get("finish_reason").and_then(Value::as_str) {
            self.finish = Some(reason.to_owned());
        }
        Ok(events)
    }
}

fn error_message(error: &Value) -> String {
    error
        .get("message")
        .and_then(Value::as_str)
        .or_else(|| error.as_str())
        .unwrap_or("未知错误")
        .chars()
        .take(300)
        .collect()
}

fn friendly(status: u16, body: &str) -> String {
    let detail = serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|value| value.get("error").map(error_message).or_else(|| value.get("message").and_then(Value::as_str).map(str::to_owned)))
        .unwrap_or_else(|| body.chars().take(200).collect());
    let hint = match status {
        401 => "API Key 不对或已失效",
        403 => "没有权限（通义的 Key 要和地域匹配）",
        404 => "地址或模型名称不对",
        429 => "请求太频繁或额度不足",
        500..=599 => "服务端出错，请稍后再试",
        _ => "请求失败",
    };
    format!("{hint}（HTTP {status}）：{detail}")
}

pub fn body(provider: &Provider, request: &Request) -> Value {
    let mut body = json!({
        "model": provider.model.trim(),
        "messages": [
            { "role": "system", "content": request.system },
            { "role": "user", "content": request.user },
        ],
        "stream": true,
        "stream_options": { "include_usage": true },
    });
    // OpenAI 新模型只认 max_completion_tokens，其他兼容服务大多只认 max_tokens。
    let field = if provider.base_url.contains("api.openai.com") { "max_completion_tokens" } else { "max_tokens" };
    body[field] = json!(request.max_tokens);
    body
}

pub async fn stream(
    provider: &Provider,
    key: Option<String>,
    request: &Request,
    emit: &mut (dyn FnMut(AiEvent) + Send),
) -> Result<Outcome> {
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(180))
        .build()
        .map_err(|error| format!("无法创建网络连接：{error}"))?;
    let url = format!("{}/chat/completions", provider.base_url.trim().trim_end_matches('/'));
    let mut builder = client.post(url).json(&body(provider, request));
    if let Some(key) = key {
        builder = builder.bearer_auth(key);
    }
    let response = builder.send().await.map_err(|error| format!("连不上模型服务：{error}"))?;
    let status = response.status();
    if !status.is_success() {
        let text = response.text().await.unwrap_or_default();
        return Err(friendly(status.as_u16(), &text));
    }
    let mut lines = SseLines::default();
    let mut result = Accumulator::default();
    let mut bytes = response.bytes_stream();
    while let Some(chunk) = bytes.next().await {
        let chunk = chunk.map_err(|error| format!("连接中断：{error}"))?;
        for data in lines.push(&chunk) {
            for event in result.apply(&data)? {
                emit(event);
            }
        }
        if result.done {
            break;
        }
    }
    for data in lines.finish() {
        for event in result.apply(&data)? {
            emit(event);
        }
    }
    match result.finish.as_deref() {
        Some("content_filter") => return Err("模型按内容策略拒绝了这次请求".into()),
        None if !result.done && result.text.is_empty() => return Err("模型没有返回内容".into()),
        _ => {}
    }
    Ok(Outcome {
        truncated: result.finish.as_deref() == Some("length"),
        model: if result.model.is_empty() { provider.model.clone() } else { result.model },
        text: result.text,
        input_tokens: result.input_tokens,
        output_tokens: result.output_tokens,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sse_lines_split_across_chunks() {
        let mut lines = SseLines::default();
        assert!(lines.push(b"data: {\"a\"").is_empty());
        assert_eq!(lines.push(b":1}\r\n\r\n: keep-alive\nevent: x\ndata:[DONE]\n"), vec!["{\"a\":1}", "[DONE]"]);
        assert!(lines.push("data: 中".as_bytes()).is_empty());
        assert_eq!(lines.finish(), vec!["中"]);
    }

    #[test]
    fn sse_lines_keep_multibyte_split_between_chunks() {
        let bytes = "data: 你好\n".as_bytes();
        let mut lines = SseLines::default();
        assert!(lines.push(&bytes[..7]).is_empty());
        assert_eq!(lines.push(&bytes[7..]), vec!["你好"]);
    }

    #[test]
    fn accumulator_collects_text_usage_and_finish() -> Result<()> {
        let mut result = Accumulator::default();
        let thinking = result.apply(r#"{"model":"deepseek-v4-pro","choices":[{"delta":{"reasoning_content":"想"}}]}"#)?;
        assert_eq!(thinking, vec![AiEvent::Thinking]);
        assert!(result.apply(r#"{"choices":[{"delta":{"reasoning_content":"再想"}}]}"#)?.is_empty());
        let events = result.apply(r#"{"choices":[{"delta":{"role":"assistant","content":"- 一"},"finish_reason":null}],"x":1}"#)?;
        assert_eq!(events, vec![AiEvent::Delta { text: "- 一".into() }]);
        result.apply(r#"{"choices":[{"delta":{"content":"\n- 二"},"finish_reason":"length"}]}"#)?;
        result.apply(r#"{"choices":[],"usage":{"prompt_tokens":12,"completion_tokens":5}}"#)?;
        result.apply("[DONE]")?;
        assert_eq!(result.text, "- 一\n- 二");
        assert_eq!((result.input_tokens, result.output_tokens), (12, 5));
        assert_eq!(result.finish.as_deref(), Some("length"));
        assert_eq!(result.model, "deepseek-v4-pro");
        assert!(result.done);
        Ok(())
    }

    #[test]
    fn accumulator_reports_errors() {
        let mut result = Accumulator::default();
        let error = result.apply(r#"{"error":{"message":"quota exceeded"}}"#).unwrap_err();
        assert!(error.contains("quota exceeded"));
        assert!(result.apply("not json").is_err());
    }

    #[test]
    fn body_uses_the_right_token_field() {
        let request = Request { system: "s".into(), user: "u".into(), max_tokens: 100 };
        let mut provider = Provider {
            id: "gpt".into(),
            kind: "openai".into(),
            base_url: "https://api.openai.com/v1".into(),
            model: " gpt-x ".into(),
            effort: None,
            max_tokens: None,
        };
        let value = body(&provider, &request);
        assert_eq!(value["max_completion_tokens"], 100);
        assert_eq!(value["model"], "gpt-x");
        assert!(value.get("max_tokens").is_none());
        provider.base_url = "https://api.deepseek.com".into();
        assert_eq!(body(&provider, &request)["max_tokens"], 100);
    }

    #[test]
    fn http_errors_are_explained() {
        let message = friendly(401, r#"{"error":{"message":"Incorrect API key"}}"#);
        assert!(message.starts_with("API Key 不对"));
        assert!(message.contains("Incorrect API key"));
        assert!(friendly(502, "<html>bad gateway</html>").contains("HTTP 502"));
    }
}
