//! Newline-delimited JSON framing over the local service endpoint.

use std::io;

use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};

use crate::ipc::MAX_MESSAGE_BYTES;

type BoxRead = Box<dyn AsyncRead + Unpin + Send>;
type BoxWrite = Box<dyn AsyncWrite + Unpin + Send>;

/// One framed connection.
pub struct Framed {
    reader: BufReader<BoxRead>,
    writer: BoxWrite,
    line: Vec<u8>,
}

impl Framed {
    pub fn new<S>(stream: S) -> Self
    where
        S: AsyncRead + AsyncWrite + Send + 'static,
    {
        let (r, w) = tokio::io::split(stream);
        Framed {
            reader: BufReader::new(Box::new(r)),
            writer: Box::new(w),
            line: Vec::with_capacity(4096),
        }
    }

    pub async fn send<T: Serialize>(&mut self, msg: &T) -> io::Result<()> {
        let mut buf = serde_json::to_vec(msg).map_err(io::Error::other)?;
        buf.push(b'\n');
        self.writer.write_all(&buf).await?;
        self.writer.flush().await
    }

    /// Receives one message; `Ok(None)` on clean end of stream.
    pub async fn recv<T: DeserializeOwned>(&mut self) -> io::Result<Option<T>> {
        self.line.clear();
        let mut limited = (&mut self.reader).take(MAX_MESSAGE_BYTES as u64 + 1);
        let n = limited.read_until(b'\n', &mut self.line).await?;
        if n == 0 {
            return Ok(None);
        }
        if self.line.len() > MAX_MESSAGE_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "message too large",
            ));
        }
        serde_json::from_slice(&self.line)
            .map(Some)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
    }
}

use tokio::io::AsyncReadExt as _;

/// Connects to the service endpoint (Unix socket path or Windows pipe name).
pub async fn connect(endpoint: &str) -> io::Result<Framed> {
    #[cfg(unix)]
    {
        let s = tokio::net::UnixStream::connect(endpoint).await?;
        Ok(Framed::new(s))
    }
    #[cfg(windows)]
    {
        use tokio::net::windows::named_pipe::ClientOptions;
        // PIPE_BUSY: every instance is serving another client.
        // FILE_NOT_FOUND: no instance is currently in the listening state,
        // which happens in the brief window while the server re-arms one
        // after accepting a connection. Both are transient; retry.
        const ERROR_FILE_NOT_FOUND: i32 = 2;
        const ERROR_PIPE_BUSY: i32 = 231;
        let mut attempts = 0;
        loop {
            match ClientOptions::new().open(endpoint) {
                Ok(c) => return Ok(Framed::new(c)),
                Err(e)
                    if matches!(
                        e.raw_os_error(),
                        Some(ERROR_PIPE_BUSY | ERROR_FILE_NOT_FOUND)
                    ) && attempts < 40 =>
                {
                    attempts += 1;
                    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                }
                Err(e) => return Err(e),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::{Request, Response};

    #[tokio::test]
    async fn roundtrip_and_size_limit() {
        let (a, b) = tokio::io::duplex(1 << 21);
        let mut a = Framed::new(a);
        let mut b = Framed::new(b);
        a.send(&Request::GetStatus).await.unwrap();
        assert_eq!(b.recv::<Request>().await.unwrap(), Some(Request::GetStatus));
        b.send(&Response::Ok).await.unwrap();
        assert_eq!(a.recv::<Response>().await.unwrap(), Some(Response::Ok));
        // Oversized frames are rejected.
        let big = format!(
            "{{\"type\":\"explain\",\"target\":\"{}\"}}",
            "a".repeat(MAX_MESSAGE_BYTES + 10)
        );
        a.send(&serde_json::from_str::<serde_json::Value>(&big).unwrap())
            .await
            .unwrap();
        assert!(b.recv::<Request>().await.is_err());
        drop(a);
    }
}
