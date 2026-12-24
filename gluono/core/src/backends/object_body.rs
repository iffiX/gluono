//! An object's bytes as a stream of chunks of a known total length, and the
//! consecutive parts a multipart upload reads from one body.

use std::future::poll_fn;
use std::io;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};

use bytes::Bytes;
use futures_core::Stream;
use tokio::io::{AsyncRead, ReadBuf};

use crate::constants::STORAGE_FILE_CHUNK_BYTES;

/// An object's bytes, as a stream that yields exactly its length. A source
/// that ends early or runs over fails the stream with an [`io::Error`].
pub struct ObjectBody {
    source: BodySource,
    length: u64,
    remaining: u64,
}

impl ObjectBody {
    /// Returns the body of a stream of chunks.
    ///
    /// # Arguments
    ///
    /// * `length` - The number of bytes the stream yields.
    pub fn new<S>(stream: S, length: u64) -> Self
    where
        S: Stream<Item = io::Result<Bytes>> + Send + 'static,
    {
        Self::of_source(BodySource::Stream(Box::pin(stream)), length)
    }

    /// Returns the body of a reader, read in chunks.
    ///
    /// # Arguments
    ///
    /// * `length` - The number of bytes read. The reader can contain more.
    pub fn from_reader<R>(reader: R, length: u64) -> Self
    where
        R: AsyncRead + Send + 'static,
    {
        Self::of_source(BodySource::Reader(Box::pin(reader)), length)
    }

    /// Returns the body of bytes in memory.
    pub fn from_bytes(bytes: Bytes) -> Self {
        let length = bytes.len() as u64;
        Self::of_source(BodySource::Bytes(Some(bytes)), length)
    }

    /// Returns the number of bytes the body yields in all.
    pub fn length(&self) -> u64 {
        self.length
    }

    /// Returns the next chunk, or `None` after the last.
    pub async fn next_chunk(&mut self) -> Option<io::Result<Bytes>> {
        poll_fn(|context| Pin::new(&mut *self).poll_next(context)).await
    }

    /// Splits the body into consecutive parts.
    pub fn into_parts(self) -> ObjectBodyParts {
        ObjectBodyParts {
            shared: Arc::new(Mutex::new(SharedBody {
                body: self,
                leftover: None,
            })),
        }
    }

    fn of_source(source: BodySource, length: u64) -> Self {
        Self {
            source,
            length,
            remaining: length,
        }
    }
}

impl Stream for ObjectBody {
    type Item = io::Result<Bytes>;

    fn poll_next(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        if self.remaining == 0 {
            return Poll::Ready(None);
        }
        let limit = usize::try_from(self.remaining)
            .unwrap_or(usize::MAX)
            .min(STORAGE_FILE_CHUNK_BYTES);
        let chunk = match &mut self.source {
            BodySource::Stream(stream) => stream.as_mut().poll_next(context),
            BodySource::Reader(reader) => poll_reader(reader.as_mut(), context, limit),
            BodySource::Bytes(bytes) => Poll::Ready(bytes.take().map(Ok)),
        };
        let chunk = match chunk {
            Poll::Pending => return Poll::Pending,
            Poll::Ready(chunk) => chunk,
        };
        let result = match chunk {
            None => Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                format!("an object body ended {} bytes early", self.remaining),
            )),
            Some(Err(error)) => Err(error),
            Some(Ok(bytes)) if bytes.len() as u64 > self.remaining => Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "an object body ran over its length",
            )),
            Some(Ok(bytes)) => {
                self.remaining -= bytes.len() as u64;
                Ok(bytes)
            }
        };
        if result.is_err() {
            self.remaining = 0;
        }
        Poll::Ready(Some(result))
    }
}

/// Consecutive parts of one body. Each part reads the next bytes of the
/// body, so a part is read whole before the next one is taken.
pub struct ObjectBodyParts {
    shared: Arc<Mutex<SharedBody>>,
}

impl ObjectBodyParts {
    /// Returns a body of the next `length` bytes.
    pub fn next_part(&self, length: u64) -> ObjectBody {
        ObjectBody::new(
            PartStream {
                shared: Arc::clone(&self.shared),
                remaining: length,
            },
            length,
        )
    }
}

/// Where an [`ObjectBody`] reads its bytes.
enum BodySource {
    Stream(Pin<Box<dyn Stream<Item = io::Result<Bytes>> + Send>>),
    Reader(Pin<Box<dyn AsyncRead + Send>>),
    Bytes(Option<Bytes>),
}

/// Reads one chunk of at most `limit` bytes.
fn poll_reader(
    reader: Pin<&mut (dyn AsyncRead + Send)>,
    context: &mut Context<'_>,
    limit: usize,
) -> Poll<Option<io::Result<Bytes>>> {
    let mut chunk = vec![0_u8; limit];
    let mut buffer = ReadBuf::new(&mut chunk);
    match reader.poll_read(context, &mut buffer) {
        Poll::Pending => Poll::Pending,
        Poll::Ready(Err(error)) => Poll::Ready(Some(Err(error))),
        Poll::Ready(Ok(())) => {
            let filled = buffer.filled().len();
            if filled == 0 {
                return Poll::Ready(None);
            }
            chunk.truncate(filled);
            Poll::Ready(Some(Ok(Bytes::from(chunk))))
        }
    }
}

/// The body the parts read, and the bytes of a chunk one part read past
/// its end.
struct SharedBody {
    body: ObjectBody,
    leftover: Option<Bytes>,
}

/// The stream of one part.
struct PartStream {
    shared: Arc<Mutex<SharedBody>>,
    remaining: u64,
}

impl Stream for PartStream {
    type Item = io::Result<Bytes>;

    fn poll_next(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        if self.remaining == 0 {
            return Poll::Ready(None);
        }
        let shared = Arc::clone(&self.shared);
        let Ok(mut shared) = shared.lock() else {
            return Poll::Ready(Some(Err(io::Error::other("an object body's lock failed"))));
        };
        let mut chunk = match shared.leftover.take() {
            Some(chunk) => chunk,
            None => match Pin::new(&mut shared.body).poll_next(context) {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(None) => return Poll::Ready(None),
                Poll::Ready(Some(Err(error))) => return Poll::Ready(Some(Err(error))),
                Poll::Ready(Some(Ok(chunk))) => chunk,
            },
        };
        let wanted = usize::try_from(self.remaining).unwrap_or(usize::MAX);
        if chunk.len() > wanted {
            shared.leftover = Some(chunk.split_off(wanted));
        }
        self.remaining -= chunk.len() as u64;
        Poll::Ready(Some(Ok(chunk)))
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
    use super::*;

    /// A stream of fixed chunks.
    struct Chunks(Vec<Bytes>);

    impl Stream for Chunks {
        type Item = io::Result<Bytes>;

        fn poll_next(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Option<Self::Item>> {
            if self.0.is_empty() {
                Poll::Ready(None)
            } else {
                Poll::Ready(Some(Ok(self.0.remove(0))))
            }
        }
    }

    async fn collect(mut body: ObjectBody) -> io::Result<Vec<u8>> {
        let mut bytes = Vec::new();
        while let Some(chunk) = body.next_chunk().await {
            bytes.extend_from_slice(&chunk?);
        }
        Ok(bytes)
    }

    fn chunks(sizes: &[usize]) -> (Chunks, Vec<u8>) {
        let mut all = Vec::new();
        let mut list = Vec::new();
        for (index, size) in sizes.iter().enumerate() {
            let chunk: Vec<u8> = (0..*size).map(|n| (n + index * 7) as u8).collect();
            all.extend_from_slice(&chunk);
            list.push(Bytes::from(chunk));
        }
        (Chunks(list), all)
    }

    #[tokio::test]
    async fn a_reader_body_yields_its_length_and_stops() {
        let data: Vec<u8> = (0..700_000_u32).map(|n| n as u8).collect();
        let body = ObjectBody::from_reader(std::io::Cursor::new(data.clone()), 600_000);
        assert_eq!(collect(body).await.unwrap(), data[..600_000]);
    }

    #[tokio::test]
    async fn a_short_source_fails_the_body() {
        let (stream, _) = chunks(&[10, 10]);
        let error = collect(ObjectBody::new(stream, 30)).await.unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
    }

    #[tokio::test]
    async fn a_long_source_fails_the_body() {
        let (stream, _) = chunks(&[10, 10]);
        let error = collect(ObjectBody::new(stream, 15)).await.unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    }

    #[tokio::test]
    async fn parts_split_chunks_at_their_boundaries() {
        let (stream, all) = chunks(&[7, 3, 12, 1, 9]);
        let parts = ObjectBody::new(stream, 32).into_parts();
        let mut joined = Vec::new();
        for length in [5, 5, 10, 12] {
            let part = collect(parts.next_part(length)).await.unwrap();
            assert_eq!(part.len() as u64, length);
            joined.extend_from_slice(&part);
        }
        assert_eq!(joined, all);
    }

    #[tokio::test]
    async fn a_part_past_the_body_fails() {
        let (stream, _) = chunks(&[4]);
        let parts = ObjectBody::new(stream, 4).into_parts();
        collect(parts.next_part(4)).await.unwrap();
        let error = collect(parts.next_part(4)).await.unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
    }
}
