//! The stream of state documents, `GET /api/events`: one `state` event per
//! change with the whole document on its `data:` line. The host follows it,
//! delivers each document in order, connects again when it ends, and says
//! when the stream opens and when it cannot be opened.

use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;

use crate::constants::{HOST_EVENTS_PATH, HOST_STATE_EVENT};
use crate::host_request::ServiceClient;

/// The parser of an event stream: bytes in, the state documents they
/// complete out.
#[derive(Debug, Default)]
pub struct EventStreamParser {
    pending: Vec<u8>,
    event: String,
    data: Vec<String>,
}

impl EventStreamParser {
    /// Adds bytes of the stream, and returns each state document they
    /// complete, in order, as JSON text. A document that is no JSON is
    /// dropped.
    pub fn push(&mut self, bytes: &[u8]) -> Vec<String> {
        self.pending.extend_from_slice(bytes);
        let mut documents = Vec::new();
        while let Some(end) = self.pending.iter().position(|byte| *byte == b'\n') {
            let line: Vec<u8> = self.pending.drain(..=end).collect();
            let line = String::from_utf8_lossy(&line);
            let line = line.trim_end_matches(['\n', '\r']);
            if let Some(document) = self.read_line(line) {
                documents.push(document);
            }
        }
        documents
    }

    /// Reads one line, and returns a document when the line ends an event.
    fn read_line(&mut self, line: &str) -> Option<String> {
        if line.is_empty() {
            let event = std::mem::take(&mut self.event);
            let data = std::mem::take(&mut self.data).join("\n");
            let is_state = event.is_empty() || event == HOST_STATE_EVENT;
            if !is_state || data.is_empty() {
                return None;
            }
            let document: Value = serde_json::from_str(&data).ok()?;
            return serde_json::to_string(&document).ok();
        }
        if line.starts_with(':') {
            return None;
        }
        let (field, value) = line.split_once(':').unwrap_or((line, ""));
        let value = value.strip_prefix(' ').unwrap_or(value);
        match field {
            "event" => value.clone_into(&mut self.event),
            "data" => self.data.push(value.to_owned()),
            _ => {}
        }
        None
    }
}

/// What the follower of the stream reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamChange {
    /// The stream is open.
    Opened,
    /// A state document, as JSON text.
    Document(String),
    /// The stream could not be opened: nothing answers, or the answer is no
    /// stream.
    Unreachable,
}

/// The follower of the service's stream of state documents.
#[derive(Debug, Clone)]
pub struct ServiceEvents {
    client: Arc<ServiceClient>,
    silence_max: Duration,
    reconnect_pause: Duration,
}

impl ServiceEvents {
    /// Returns the follower of the stream of a service.
    ///
    /// # Arguments
    ///
    /// * `silence_max` - How long it waits for the stream's next bytes
    ///   before it connects again.
    /// * `reconnect_pause` - The pause before it connects again.
    pub fn new(
        client: Arc<ServiceClient>,
        silence_max: Duration,
        reconnect_pause: Duration,
    ) -> Self {
        Self {
            client,
            silence_max,
            reconnect_pause,
        }
    }

    /// Follows the stream for ever: reports each opening, each document in
    /// order and each failed opening, and connects again after the stream
    /// ends, fails or stays silent.
    pub async fn follow(&self, mut report: impl FnMut(StreamChange)) {
        loop {
            self.follow_once(&mut report).await;
            tokio::time::sleep(self.reconnect_pause).await;
        }
    }

    /// Follows one connection of the stream until it ends.
    async fn follow_once(&self, report: &mut impl FnMut(StreamChange)) {
        let response = match self.client.open_events(HOST_EVENTS_PATH).await {
            Ok(response) if response.status().is_success() => response,
            _ => {
                report(StreamChange::Unreachable);
                return;
            }
        };
        report(StreamChange::Opened);
        let mut response = response;
        let mut parser = EventStreamParser::default();
        while let Ok(Ok(Some(bytes))) =
            tokio::time::timeout(self.silence_max, response.chunk()).await
        {
            for document in parser.push(&bytes) {
                report(StreamChange::Document(document));
            }
        }
    }
}

#[cfg(test)]
// A test fails by panicking.
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented,
    clippy::indexing_slicing
)]
mod tests {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::thread;

    use tokio::sync::mpsc;

    use super::*;
    use crate::host_request::service_origin;

    #[test]
    fn documents_come_out_in_order_across_chunks_and_comments() {
        let mut parser = EventStreamParser::default();
        assert!(parser.push(b": hello\n\nevent: st").is_empty());
        assert_eq!(
            parser.push(b"ate\r\ndata: {\"n\": 1}\r\n\r\nevent: state\ndata: {\"n\":"),
            ["{\"n\":1}"]
        );
        assert_eq!(
            parser.push(b" 2}\n\n: keep\n\nevent: state\ndata: {\"n\":3}\n\n"),
            ["{\"n\":2}", "{\"n\":3}"]
        );
    }

    #[test]
    fn other_events_and_data_that_is_no_json_are_dropped() {
        let mut parser = EventStreamParser::default();
        let documents = parser.push(
            b"event: other\ndata: {\"n\":1}\n\nevent: state\ndata: alert(1)\n\n\
              event: state\ndata: {\"a\":\n\ndata: [1]\n\n",
        );
        assert_eq!(documents, ["[1]"]);
    }

    /// A fake stream: the first connection sends documents 1 to 3 and
    /// closes, the second sends 4 and stays open until a third connection
    /// ends the fake, which then listens no more.
    fn fake_stream() -> (u16, thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = thread::spawn(move || {
            for (connection, numbers) in [[1, 2, 3].as_slice(), [4].as_slice()]
                .into_iter()
                .enumerate()
            {
                let (stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream);
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line == "\r\n" {
                        break;
                    }
                }
                let mut stream = reader.into_inner();
                let mut body =
                    String::from("HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\n\r\n");
                for number in numbers {
                    body.push_str(&format!(
                        ": beat\n\nevent: state\ndata: {{\"n\": {number}}}\n\n"
                    ));
                }
                stream.write_all(body.as_bytes()).unwrap();
                if connection == 1 {
                    let _ = listener.accept();
                }
            }
        });
        (port, server)
    }

    #[tokio::test]
    async fn the_stream_delivers_documents_in_order_and_connects_again() {
        let (port, server) = fake_stream();
        let scratch = tempfile::tempdir().unwrap();
        let client = Arc::new(
            ServiceClient::new(service_origin(port).unwrap(), scratch.path().into()).unwrap(),
        );
        let events = ServiceEvents::new(client, Duration::from_secs(30), Duration::from_millis(10));
        let (sender, mut received) = mpsc::unbounded_channel();
        let follower = tokio::spawn(async move {
            events
                .follow(move |change| {
                    let _ = sender.send(change);
                })
                .await;
        });
        let mut changes = Vec::new();
        let document = |n: u8| StreamChange::Document(format!("{{\"n\":{n}}}"));
        while changes.last() != Some(&document(4)) {
            let change = tokio::time::timeout(Duration::from_secs(30), received.recv())
                .await
                .unwrap()
                .unwrap();
            changes.push(change);
        }
        assert_eq!(
            changes,
            [
                StreamChange::Opened,
                document(1),
                document(2),
                document(3),
                StreamChange::Opened,
                document(4),
            ]
        );
        std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        server.join().unwrap();
        let after = tokio::time::timeout(Duration::from_secs(30), received.recv())
            .await
            .unwrap()
            .unwrap();
        follower.abort();
        assert_eq!(after, StreamChange::Unreachable);
    }
}
