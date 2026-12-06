//! AsyncRead + AsyncWrite byte-stream adapters for WebSocket frames (feeding Yamux)
//! plus length-prefixed control-frame IO helpers.

use std::io;
use std::pin::Pin;
use std::task::{Context, Poll};

use axum::extract::ws::{Message, WebSocket};
use bytes::{Buf, Bytes, BytesMut};
use futures_util::{Sink, Stream};
use telpora_protocol::{ControlFrame, MAX_FRAME_BYTES, decode_control, encode_control};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf};

use crate::Error;

/// Adapts an Axum [`WebSocket`] into a byte stream (`AsyncRead + AsyncWrite`) for Yamux.
pub struct WsIo {
    ws: WebSocket,
    read_buf: BytesMut,
    pending_write: Option<Bytes>,
}

impl WsIo {
    #[must_use]
    pub fn new(ws: WebSocket) -> Self {
        Self {
            ws,
            read_buf: BytesMut::new(),
            pending_write: None,
        }
    }
}

impl AsyncRead for WsIo {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        if !self.read_buf.is_empty() {
            let to_copy = self.read_buf.len().min(buf.remaining());
            buf.put_slice(&self.read_buf.split_to(to_copy));
            return Poll::Ready(Ok(()));
        }

        loop {
            match Pin::new(&mut self.ws).poll_next(cx) {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(None) => return Poll::Ready(Ok(())),
                Poll::Ready(Some(Err(err))) => {
                    return Poll::Ready(Err(io::Error::new(io::ErrorKind::BrokenPipe, err)));
                }
                Poll::Ready(Some(Ok(msg))) => match msg {
                    Message::Binary(data) => {
                        if data.is_empty() {
                            continue;
                        }
                        let to_copy = data.len().min(buf.remaining());
                        buf.put_slice(&data[..to_copy]);
                        if to_copy < data.len() {
                            self.read_buf.extend_from_slice(&data[to_copy..]);
                        }
                        return Poll::Ready(Ok(()));
                    }
                    Message::Close(_) => return Poll::Ready(Ok(())),
                    Message::Ping(_) | Message::Pong(_) | Message::Text(_) => continue,
                },
            }
        }
    }
}

impl AsyncWrite for WsIo {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        if buf.is_empty() {
            return Poll::Ready(Ok(0));
        }

        if let Some(pending) = self.pending_write.take() {
            match Pin::new(&mut self.ws).poll_ready(cx) {
                Poll::Pending => {
                    self.pending_write = Some(pending);
                    return Poll::Pending;
                }
                Poll::Ready(Err(err)) => {
                    return Poll::Ready(Err(io::Error::new(io::ErrorKind::BrokenPipe, err)));
                }
                Poll::Ready(Ok(())) => {
                    if let Err(err) = Pin::new(&mut self.ws).start_send(Message::Binary(pending)) {
                        return Poll::Ready(Err(io::Error::new(io::ErrorKind::BrokenPipe, err)));
                    }
                }
            }
        }

        match Pin::new(&mut self.ws).poll_ready(cx) {
            Poll::Pending => Poll::Pending,
            Poll::Ready(Err(err)) => {
                Poll::Ready(Err(io::Error::new(io::ErrorKind::BrokenPipe, err)))
            }
            Poll::Ready(Ok(())) => {
                let len = buf.len();
                let payload = Bytes::copy_from_slice(buf);
                if let Err(err) = Pin::new(&mut self.ws).start_send(Message::Binary(payload)) {
                    return Poll::Ready(Err(io::Error::new(io::ErrorKind::BrokenPipe, err)));
                }
                Poll::Ready(Ok(len))
            }
        }
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        if let Some(pending) = self.pending_write.take() {
            match Pin::new(&mut self.ws).poll_ready(cx) {
                Poll::Pending => {
                    self.pending_write = Some(pending);
                    return Poll::Pending;
                }
                Poll::Ready(Err(err)) => {
                    return Poll::Ready(Err(io::Error::new(io::ErrorKind::BrokenPipe, err)));
                }
                Poll::Ready(Ok(())) => {
                    if let Err(err) = Pin::new(&mut self.ws).start_send(Message::Binary(pending)) {
                        return Poll::Ready(Err(io::Error::new(io::ErrorKind::BrokenPipe, err)));
                    }
                }
            }
        }
        Pin::new(&mut self.ws)
            .poll_flush(cx)
            .map_err(|err| io::Error::new(io::ErrorKind::BrokenPipe, err))
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.ws)
            .poll_close(cx)
            .map_err(|err| io::Error::new(io::ErrorKind::BrokenPipe, err))
    }
}

/// Writes a length-prefixed [`ControlFrame`] onto an async stream and flushes it.
pub async fn write_control<W: AsyncWrite + Unpin>(
    writer: &mut W,
    frame: &ControlFrame,
) -> Result<(), Error> {
    let encoded = encode_control(frame)?;
    writer.write_all(&encoded).await?;
    writer.flush().await?;
    Ok(())
}

/// Reads a single length-prefixed [`ControlFrame`] enforcing [`MAX_FRAME_BYTES`].
pub async fn read_control<R: AsyncRead + Unpin>(reader: &mut R) -> Result<ControlFrame, Error> {
    let mut len_buf = [0u8; 4];
    reader.read_exact(&mut len_buf).await?;
    let len = u32::from_be_bytes(len_buf) as usize;
    if len > MAX_FRAME_BYTES {
        return Err(Error::Protocol(telpora_protocol::Error::FrameTooLarge {
            size: len,
            max: MAX_FRAME_BYTES,
        }));
    }
    let mut raw = vec![0u8; 4 + len];
    raw[..4].copy_from_slice(&len_buf);
    reader.read_exact(&mut raw[4..]).await?;
    let (frame, _) = decode_control(&raw)?;
    Ok(frame)
}

/// Helper to read remaining buffered bytes cleanly (suppressing unused `Buf` lints).
#[allow(dead_code)]
pub fn remaining_len(buf: &BytesMut) -> usize {
    buf.remaining()
}
