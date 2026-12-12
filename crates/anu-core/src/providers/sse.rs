//! Incremental Server-Sent Events (SSE) parser for streaming LLM responses.

/// Buffers arbitrary byte chunks and yields complete SSE `data:` payloads.
#[derive(Default)]
pub struct SseParser {
    buffer: String,
    event_data_lines: Vec<String>,
}

impl SseParser {
    pub fn push_bytes(&mut self, bytes: &[u8]) -> Vec<String> {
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
                    events.push(self.event_data_lines.join("\n"));
                    self.event_data_lines.clear();
                }
                continue;
            }

            if line.starts_with(':') {
                continue;
            }

            if let Some(rest) = line.strip_prefix("data:") {
                self.event_data_lines
                    .push(rest.strip_prefix(' ').unwrap_or(rest).to_string());
            }
        }

        events
    }

    pub fn flush(&mut self) -> Option<String> {
        if !self.buffer.trim().is_empty() {
            let line = self.buffer.trim().to_string();
            self.buffer.clear();
            if let Some(rest) = line.strip_prefix("data:") {
                self.event_data_lines
                    .push(rest.strip_prefix(' ').unwrap_or(rest).to_string());
            }
        }
        if self.event_data_lines.is_empty() {
            None
        } else {
            let joined = self.event_data_lines.join("\n");
            self.event_data_lines.clear();
            Some(joined)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::SseParser;

    #[test]
    fn parses_split_sse_chunks_cleanly() {
        let mut parser = SseParser::default();
        assert!(parser.push_bytes(b"data: {\"delta\":\"hel").is_empty());
        let events = parser.push_bytes(b"lo\"}\n\ndata: [DONE]\n\n");
        assert_eq!(events, vec!["{\"delta\":\"hello\"}", "[DONE]"]);
    }
}
