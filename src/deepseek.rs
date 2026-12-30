use anyhow::{Result, anyhow};
use futures::StreamExt;
use serde_json::{Value, json};
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use tokio::sync::mpsc::UnboundedSender;

pub struct TranslateRequest {
    pub api_key: String,
    pub base_url: String,
    pub model: String,
    pub text: String,
    pub source: String,
    pub target: String,
}

pub enum TranslateEvent {
    Delta(String),
    Done {
        ok: bool,
        message: String,
        elapsed: Duration,
    },
}

fn runtime() -> &'static tokio::runtime::Runtime {
    static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("failed to build tokio runtime")
    })
}

pub fn spawn_translate(request: TranslateRequest, tx: UnboundedSender<TranslateEvent>) {
    runtime().spawn(async move {
        let started = Instant::now();
        let result = run(&request, &tx).await;
        let (ok, message) = match result {
            Ok(()) => (true, String::new()),
            Err(err) => (false, format!("{err:#}")),
        };
        if tx.is_closed() {
            return;
        }
        let _ = tx.send(TranslateEvent::Done {
            ok,
            message,
            elapsed: started.elapsed(),
        });
    });
}

fn build_system_prompt(source: &str, target: &str) -> String {
    let mut prompt = String::from(
        "你是一名专业翻译，精通多种语言。请把用户发来的文本翻译成目标语言，严格遵守：\n\
         1. 只输出译文，不要任何解释、前言、注释或原文；\n\
         2. 保留原文的段落、换行、标点风格、Markdown 结构、代码块与占位符；\n\
         3. 代码、URL、专有名词、品牌名保持原样；\n\
         4. 语气和正式程度与原文一致。",
    );
    if source == "auto" {
        prompt.push_str(&format!("\n目标语言：{target}。原文语言由你自动判断。"));
        if target == "中文" {
            prompt.push_str("\n特殊规则：如果原文已经是中文，则改为翻译成英文（English）。");
        }
    } else {
        prompt.push_str(&format!("\n原文语言：{source}。目标语言：{target}。"));
    }
    prompt
}

async fn run(request: &TranslateRequest, tx: &UnboundedSender<TranslateEvent>) -> Result<()> {
    let base_url = request.base_url.trim().trim_end_matches('/');
    let url = format!("{base_url}/chat/completions");
    let body = json!({
        "model": request.model,
        "stream": true,
        "temperature": 0.3,
        "messages": [
            { "role": "system", "content": build_system_prompt(&request.source, &request.target) },
            { "role": "user", "content": request.text },
        ],
    });

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(120))
        .connect_timeout(Duration::from_secs(20))
        .build()?;
    let response = client
        .post(&url)
        .bearer_auth(request.api_key.trim())
        .json(&body)
        .send()
        .await?;

    let status = response.status();
    if !status.is_success() {
        let text = response.text().await.unwrap_or_default();
        let detail = serde_json::from_str::<Value>(&text)
            .ok()
            .and_then(|v| v["error"]["message"].as_str().map(str::to_string))
            .unwrap_or_else(|| {
                let trimmed = text.trim();
                if trimmed.chars().count() > 300 {
                    trimmed.chars().take(300).collect::<String>() + "…"
                } else {
                    trimmed.to_string()
                }
            });
        let hint = match status.as_u16() {
            401 => Some("API Key 无效或已失效，请在设置中更新"),
            402 => Some("账户余额不足，请前往 DeepSeek 平台充值"),
            404 => Some("接口地址不正确，请检查设置"),
            422 => Some("请求参数不合法，请检查模型设置"),
            429 => Some("请求过于频繁，请稍后再试"),
            500..=503 => Some("DeepSeek 服务器暂时不可用，请稍后再试"),
            _ => None,
        };
        let mut message = format!("HTTP {status}");
        if !detail.is_empty() {
            message.push_str(&format!("：{detail}"));
        }
        if let Some(hint) = hint {
            message.push_str(&format!(
                "
提示：{hint}"
            ));
        }
        return Err(anyhow!(message));
    }

    let mut stream = response.bytes_stream();
    let mut buffer: Vec<u8> = Vec::new();
    while let Some(chunk) = stream.next().await {
        buffer.extend_from_slice(&chunk?);
        while let Some(pos) = buffer.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = buffer.drain(..=pos).collect();
            let line = String::from_utf8_lossy(&line);
            let line = line.trim();
            if line.is_empty() || line.starts_with(':') {
                continue;
            }
            let Some(data) = line.strip_prefix("data:") else {
                continue;
            };
            let data = data.trim();
            if data == "[DONE]" {
                return Ok(());
            }
            if let Some(delta) = parse_delta(data)
                && tx.send(TranslateEvent::Delta(delta)).is_err()
            {
                return Ok(());
            }
        }
    }
    Ok(())
}

fn parse_delta(data: &str) -> Option<String> {
    let value: Value = serde_json::from_str(data).ok()?;
    let content = value["choices"][0]["delta"]["content"].as_str()?;
    (!content.is_empty()).then(|| content.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore] // 需要网络：cargo test -- --ignored
    fn invalid_key_reports_http_401() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        spawn_translate(
            TranslateRequest {
                api_key: "sk-invalid-key-for-test".into(),
                base_url: "https://api.deepseek.com".into(),
                model: "deepseek-chat".into(),
                text: "Hello".into(),
                source: "自动检测".into(),
                target: "中文".into(),
            },
            tx,
        );
        let mut got_done = None;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while got_done.is_none() {
            assert!(
                deadline > std::time::Instant::now(),
                "timed out waiting for Done"
            );
            match rx.blocking_recv() {
                Some(TranslateEvent::Delta(_)) => {}
                Some(event @ TranslateEvent::Done { .. }) => got_done = Some(event),
                None => break,
            }
        }
        match got_done {
            Some(TranslateEvent::Done { ok, message, .. }) => {
                assert!(!ok);
                assert!(message.contains("401"), "unexpected message: {message}");
                println!("OK: {message}");
            }
            _ => panic!("no Done event received"),
        }
    }
}
