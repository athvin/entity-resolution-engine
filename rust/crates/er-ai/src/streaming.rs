//! Claude event framing shared by the caller of Messages and Bedrock streams.

use std::error::Error;
use std::future::Future;
use std::pin::Pin;

use serde_json::Value;

use crate::anthropic::Usage;

const MAX_EVENT_BYTES: usize = 256 * 1024;
const MAX_BLOCKS: usize = 64;

/// The conversation turn and tool declarations to pass to a provider.
pub struct ChatRequest<'a> {
    pub system: &'a str,
    pub messages: &'a [Value],
    pub tools: &'a [Value],
    pub max_tokens: u32,
}

#[derive(Debug, thiserror::Error)]
pub enum StreamError {
    #[error("the provider does not support streamed turns")]
    Unsupported,
    #[error("the model provider returned HTTP {0}")]
    Refused(u16),
    #[error("receiving a model stream")]
    Transport(#[source] Box<dyn Error + Send + Sync>),
    #[error("decoding a model stream event")]
    Decode(#[source] serde_json::Error),
    #[error("the provider sent an invalid stream event: {0}")]
    Protocol(&'static str),
    #[error("the model provider interrupted the stream")]
    Interrupted,
}

impl StreamError {
    pub fn transport(error: impl Error + Send + Sync + 'static) -> Self {
        Self::Transport(Box::new(error))
    }
}

pub type NextEvent<'a> =
    Pin<Box<dyn Future<Output = Result<Option<Value>, StreamError>> + Send + 'a>>;
pub type StartStream<'a> =
    Pin<Box<dyn Future<Output = Result<Box<dyn EventReader>, StreamError>> + Send + 'a>>;

/// A provider stream after transport framing has been removed.
pub trait EventReader: Send {
    fn next_event(&mut self) -> NextEvent<'_>;
}

/// Decode a complete JSON event, including a Bedrock payload part.
pub fn decode_event(event: &[u8]) -> Result<Value, StreamError> {
    if event.len() > MAX_EVENT_BYTES {
        return Err(StreamError::Protocol("event exceeds the allowed size"));
    }
    serde_json::from_slice(event).map_err(StreamError::Decode)
}

pub(crate) struct MessagesEvents {
    response: reqwest::Response,
    framing: SseFraming,
}

impl MessagesEvents {
    pub(crate) fn new(response: reqwest::Response) -> Self {
        Self {
            response,
            framing: SseFraming::default(),
        }
    }
}

impl EventReader for MessagesEvents {
    fn next_event(&mut self) -> NextEvent<'_> {
        Box::pin(async {
            loop {
                if let Some(event) = self.framing.take_event()? {
                    return Ok(Some(event));
                }
                let Some(chunk) = self
                    .response
                    .chunk()
                    .await
                    .map_err(StreamError::transport)?
                else {
                    return self.framing.finish();
                };
                self.framing.bytes.extend_from_slice(&chunk);
            }
        })
    }
}

#[derive(Default)]
struct SseFraming {
    bytes: Vec<u8>,
}

impl SseFraming {
    fn take_event(&mut self) -> Result<Option<Value>, StreamError> {
        loop {
            let boundary = self
                .bytes
                .iter()
                .enumerate()
                .filter(|(_, byte)| **byte == b'\n')
                .find_map(|(idx, _)| {
                    let tail = &self.bytes[idx + 1..];
                    if tail.starts_with(b"\n") {
                        Some((idx, 2))
                    } else if tail.starts_with(b"\r\n") {
                        Some((idx, 3))
                    } else {
                        None
                    }
                });
            let Some((end, sep_len)) = boundary else {
                if self.bytes.len() > MAX_EVENT_BYTES {
                    return Err(StreamError::Protocol("event exceeds the allowed size"));
                }
                return Ok(None);
            };
            if end > MAX_EVENT_BYTES {
                return Err(StreamError::Protocol("event exceeds the allowed size"));
            }
            let mut data = Vec::new();
            for line in self.bytes[..end].split(|byte| *byte == b'\n') {
                let line = line.strip_suffix(b"\r").unwrap_or(line);
                if let Some(value) = line.strip_prefix(b"data:") {
                    if !data.is_empty() {
                        data.push(b'\n');
                    }
                    data.extend_from_slice(value.strip_prefix(b" ").unwrap_or(value));
                }
            }
            self.bytes.drain(..end + sep_len);
            if !data.is_empty() {
                return decode_event(&data).map(Some);
            }
        }
    }

    fn finish(&self) -> Result<Option<Value>, StreamError> {
        if self.bytes.is_empty() {
            Ok(None)
        } else {
            Err(StreamError::Interrupted)
        }
    }
}

/// An update that can be forwarded before the model turn has finished.
#[derive(Debug, PartialEq, Eq)]
pub enum RoundUpdate {
    None,
    Text(String),
    Complete,
}

/// A complete provider turn, including the content needed to resume after tools.
pub struct CompletedRound {
    pub content: Vec<Value>,
    pub usage: Usage,
    pub model: Option<String>,
    pub stop_reason: Option<String>,
}

/// One structured tool request in a completed model turn.
pub struct ToolCall<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub input: &'a Value,
}

impl CompletedRound {
    pub fn tool_calls(&self) -> impl Iterator<Item = ToolCall<'_>> {
        self.content.iter().filter_map(|block| {
            (block["type"] == "tool_use").then_some(())?;
            Some(ToolCall {
                id: block["id"].as_str()?,
                name: block["name"].as_str()?,
                input: block.get("input")?,
            })
        })
    }
}

#[derive(Default)]
pub struct RoundBuilder {
    blocks: Vec<Block>,
    usage: Usage,
    model: Option<String>,
    stop_reason: Option<String>,
    started: bool,
    complete: bool,
}

struct Block {
    value: Value,
    input: String,
    closed: bool,
}

impl RoundBuilder {
    /// Apply a provider event. Usage counts are cumulative within one turn.
    pub fn push(&mut self, event: &Value) -> Result<RoundUpdate, StreamError> {
        match event["type"].as_str() {
            Some("error") => return Err(StreamError::Interrupted),
            Some("message_start") => {
                if self.started {
                    return Err(StreamError::Protocol("duplicate message start"));
                }
                self.started = true;
                self.model = event["message"]["model"].as_str().map(str::to_owned);
                self.update_usage(&event["message"]["usage"]);
            }
            Some("content_block_start") => {
                if !self.started
                    || self.blocks.len() >= MAX_BLOCKS
                    || index(event)? != self.blocks.len()
                {
                    return Err(StreamError::Protocol("unexpected content block"));
                }
                let value = event["content_block"].clone();
                if !value.is_object() {
                    return Err(StreamError::Protocol("missing content block"));
                }
                let initial_text = value["text"]
                    .as_str()
                    .filter(|text| value["type"] == "text" && !text.is_empty())
                    .map(str::to_owned);
                self.blocks.push(Block {
                    value,
                    input: String::new(),
                    closed: false,
                });
                if let Some(text) = initial_text {
                    return Ok(RoundUpdate::Text(text));
                }
            }
            Some("content_block_delta") => return self.block(event)?.delta(&event["delta"]),
            Some("content_block_stop") => self.block(event)?.close()?,
            Some("message_delta") => {
                self.update_usage(&event["usage"]);
                if let Some(reason) = event["delta"]["stop_reason"].as_str() {
                    self.stop_reason = Some(reason.to_owned());
                }
            }
            Some("message_stop") => {
                if !self.started || self.complete || self.blocks.iter().any(|block| !block.closed) {
                    return Err(StreamError::Protocol("unexpected message stop"));
                }
                self.complete = true;
                return Ok(RoundUpdate::Complete);
            }
            _ => {}
        }
        Ok(RoundUpdate::None)
    }

    fn block(&mut self, event: &Value) -> Result<&mut Block, StreamError> {
        self.blocks
            .get_mut(index(event)?)
            .filter(|block| !block.closed)
            .ok_or(StreamError::Protocol("content block is not open"))
    }

    fn update_usage(&mut self, usage: &Value) {
        if let Some(input) = usage["input_tokens"].as_u64() {
            self.usage.input_tokens = input;
        }
        if let Some(output) = usage["output_tokens"].as_u64() {
            self.usage.output_tokens = output;
        }
    }

    /// Return only completed rounds for tool execution and usage recording.
    pub fn finish(self) -> Result<CompletedRound, StreamError> {
        if !self.complete {
            return Err(StreamError::Interrupted);
        }
        Ok(CompletedRound {
            content: self.blocks.into_iter().map(|block| block.value).collect(),
            usage: self.usage,
            model: self.model,
            stop_reason: self.stop_reason,
        })
    }
}

fn index(event: &Value) -> Result<usize, StreamError> {
    event["index"]
        .as_u64()
        .and_then(|index| usize::try_from(index).ok())
        .ok_or(StreamError::Protocol("missing block index"))
}

impl Block {
    fn delta(&mut self, delta: &Value) -> Result<RoundUpdate, StreamError> {
        match delta["type"].as_str() {
            Some("input_json_delta") => append(&mut self.input, field(delta, "partial_json")?)?,
            Some("text_delta") => {
                let text = field(delta, "text")?;
                self.append_field("text", text)?;
                return Ok(RoundUpdate::Text(text.to_owned()));
            }
            Some("thinking_delta") => self.append_field("thinking", field(delta, "thinking")?)?,
            Some("signature_delta") => {
                self.append_field("signature", field(delta, "signature")?)?;
            }
            _ => {}
        }
        Ok(RoundUpdate::None)
    }

    fn append_field(&mut self, name: &str, suffix: &str) -> Result<(), StreamError> {
        let old = std::mem::take(&mut self.value[name]);
        let mut text = match old {
            Value::String(text) => text,
            _ => String::new(),
        };
        append(&mut text, suffix)?;
        self.value[name] = Value::String(text);
        Ok(())
    }

    fn close(&mut self) -> Result<(), StreamError> {
        if self.value["type"] == "tool_use" {
            if !self.input.is_empty() {
                self.value["input"] = decode_event(self.input.as_bytes())?;
            }
            if !self.value["input"].is_object() {
                return Err(StreamError::Protocol("invalid tool arguments"));
            }
            field(&self.value, "id")?;
            field(&self.value, "name")?;
        }
        self.closed = true;
        Ok(())
    }
}

fn field<'a>(value: &'a Value, key: &str) -> Result<&'a str, StreamError> {
    value[key]
        .as_str()
        .ok_or(StreamError::Protocol("missing text field"))
}

fn append(text: &mut String, suffix: &str) -> Result<(), StreamError> {
    if text.len() + suffix.len() > MAX_EVENT_BYTES {
        return Err(StreamError::Protocol(
            "content block exceeds the allowed size",
        ));
    }
    text.push_str(suffix);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn sse_accepts_fragmented_lines_comments_and_multibyte_text() {
        let stream = ": keepalive\r\n\r\nevent: content_block_delta\r\ndata: {\"text\":\"café\",\r\ndata: \"index\":0}\r\n\r\ndata: {\"type\":\"message_stop\"}\n\n";
        let mut framing = SseFraming::default();
        let mut events = Vec::new();
        for byte in stream.bytes() {
            framing.bytes.push(byte);
            if let Some(event) = framing.take_event().unwrap() {
                events.push(event);
            }
        }
        assert_eq!(
            events,
            [
                json!({"text":"café","index":0}),
                json!({"type":"message_stop"})
            ]
        );
        assert!(framing.finish().unwrap().is_none());
    }

    #[test]
    fn sse_rejects_an_oversized_or_incomplete_frame() {
        let mut framing = SseFraming {
            bytes: b"data: {".to_vec(),
        };
        assert!(framing.take_event().unwrap().is_none());
        assert!(matches!(framing.finish(), Err(StreamError::Interrupted)));
        framing.bytes.resize(MAX_EVENT_BYTES + 1, b'x');
        assert!(matches!(
            framing.take_event(),
            Err(StreamError::Protocol(_))
        ));
    }

    #[test]
    fn a_turn_collects_tools_and_uses_the_last_cumulative_count() {
        let mut round = RoundBuilder::default();
        for event in [
            json!({"type":"message_start","message":{"model":"fixture","usage":{"input_tokens":24,"output_tokens":1}}}),
            json!({"type":"content_block_start","index":0,"content_block":{"type":"tool_use","id":"tool-one","name":"list_jobs","input":{}}}),
            json!({"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":"{\"lim"}}),
            json!({"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":"it\":4}"}}),
            json!({"type":"content_block_stop","index":0}),
            json!({"type":"message_delta","usage":{"output_tokens":9}}),
            json!({"type":"message_delta","usage":{"output_tokens":12},"delta":{"stop_reason":"tool_use"}}),
        ] {
            assert_eq!(round.push(&event).unwrap(), RoundUpdate::None);
        }
        assert_eq!(
            round.push(&json!({"type":"message_stop"})).unwrap(),
            RoundUpdate::Complete
        );
        let complete = round.finish().unwrap();
        assert_eq!(
            complete.usage,
            Usage {
                input_tokens: 24,
                output_tokens: 12
            }
        );
        let tool = complete.tool_calls().next().unwrap();
        assert_eq!(tool.id, "tool-one");
        assert_eq!(tool.name, "list_jobs");
        assert_eq!(*tool.input, json!({"limit":4}));
    }

    #[test]
    fn an_interrupted_turn_never_yields_a_finished_message() {
        let mut round = RoundBuilder::default();
        round
            .push(&json!({"type":"message_start","message":{}}))
            .unwrap();
        assert_eq!(round.push(&json!({"type":"content_block_start","index":0,"content_block":{"type":"text","text":"First, "}})).unwrap(), RoundUpdate::Text("First, ".to_owned()));
        assert_eq!(round.push(&json!({"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"partial "}})).unwrap(), RoundUpdate::Text("partial ".to_owned()));
        assert!(matches!(
            round.push(&json!({"type":"error"})),
            Err(StreamError::Interrupted)
        ));
        assert!(matches!(round.finish(), Err(StreamError::Interrupted)));
    }
}
