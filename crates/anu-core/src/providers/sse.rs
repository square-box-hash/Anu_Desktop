//! Incremental Server-Sent Events (SSE) parser for streaming LLM responses.
//!
//! Handles arbitrary TCP chunk splits, `\r\n` and `\n` line endings, comment
//! lines (`:`), `event:` names, and multi-line `data:` fields joined with `\n`.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SseEvent {
    pub event: Option<String>,
    pub data: String,
}

/// Buffers arbitrary byte chunks and yields complete SSE events.
#[derive(Default)]
pub struct SseParser {
    buffer: String,
    current_event: Option<String>,
    event_data_lines: Vec<String>,
}

impl SseParser {
    pub fn push_bytes(&mut self, bytes: &[u8]) -> Vec<SseEvent> {
        let text = String::from_utf8_lossy(bytes);
        self.buffer.push_str(&text);

        let mut events = Vec::new();
        while let Some(newline_pos) = self.buffer.find('\n') {
            let mut line = self.buffer[..newline_pos].to_string();
            self.buffer.drain(..=newline_pos);

            if line.ends_with('\r') {
                line.pop();
            }

            if line.is_empty() {
                if !self.event_data_lines.is_empty() {
                    events.push(SseEvent {
                        event: self.current_event.take(),
                        data: self.event_data_lines.join("\n"),
                    });
                    self.event_data_lines.clear();
                } else {
                    self.current_event = None;
                }
                continue;
            }

            if line.starts_with(':') {
                continue;
            }

            if let Some(rest) = line.strip_prefix("event:") {
                self.current_event = Some(rest.strip_prefix(' ').unwrap_or(rest).to_string());
            } else if let Some(rest) = line.strip_prefix("data:") {
                self.event_data_lines
                    .push(rest.strip_prefix(' ').unwrap_or(rest).to_string());
            }
        }

        events
    }

    pub fn flush(&mut self) -> Option<SseEvent> {
        if !self.buffer.trim().is_empty() {
            let line = self.buffer.trim_end_matches(['\r', '\n']).to_string();
            self.buffer.clear();
            if let Some(rest) = line.strip_prefix("event:") {
                self.current_event = Some(rest.strip_prefix(' ').unwrap_or(rest).to_string());
            } else if let Some(rest) = line.strip_prefix("data:") {
                self.event_data_lines
                    .push(rest.strip_prefix(' ').unwrap_or(rest).to_string());
            }
        }
        if self.event_data_lines.is_empty() {
            self.current_event = None;
            None
        } else {
            let event = self.current_event.take();
            let data = self.event_data_lines.join("\n");
            self.event_data_lines.clear();
            Some(SseEvent { event, data })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{SseEvent, SseParser};

    #[test]
    fn parses_split_sse_chunks_cleanly() {
        let mut parser = SseParser::default();
        assert!(parser.push_bytes(b"data: {\"delta\":\"hel").is_empty());
        let events = parser.push_bytes(b"lo\"}\n\ndata: [DONE]\n\n");
        assert_eq!(
            events,
            vec![
                SseEvent {
                    event: None,
                    data: String::from("{\"delta\":\"hello\"}"),
                },
                SseEvent {
                    event: None,
                    data: String::from("[DONE]"),
                },
            ]
        );
    }

    #[test]
    fn parses_named_and_multiline_events() {
        let mut parser = SseParser::default();
        let events = parser.push_bytes(
            b": keepalive\r\nevent: content_block_delta\r\ndata: {\"a\":\r\ndata: 1}\r\n\r\n",
        );
        assert_eq!(
            events,
            vec![SseEvent {
                event: Some(String::from("content_block_delta")),
                data: String::from("{\"a\":\n1}"),
            }]
        );
    }
}
