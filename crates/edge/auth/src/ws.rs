//! Minimal RFC 6455 client for the loopback `DevTools` endpoint: text frames,
//! fragmentation, ping/pong, close. TLS and extensions are never needed here.

use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const MAX_MESSAGE_BYTES: usize = 32 * 1024 * 1024;

pub(crate) struct WsClient {
    stream: TcpStream,
    buf: Vec<u8>,
    partial: Vec<u8>,
    mask_seed: u32,
}

impl WsClient {
    pub(crate) fn connect(port: u16, path: &str) -> io::Result<Self> {
        let mut stream = TcpStream::connect(("127.0.0.1", port))?;
        stream.set_read_timeout(Some(Duration::from_secs(5)))?;
        let req = format!(
            "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nUpgrade: websocket\r\n\
Connection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
Sec-WebSocket-Version: 13\r\n\r\n"
        );
        stream.write_all(req.as_bytes())?;
        let mut head = Vec::new();
        let mut byte = [0_u8; 1];
        while !head.ends_with(b"\r\n\r\n") {
            if stream.read(&mut byte)? == 0 || head.len() > 8192 {
                return Err(io::Error::other("devtools handshake closed"));
            }
            head.extend_from_slice(&byte);
        }
        let status = String::from_utf8_lossy(&head);
        if !status.starts_with("HTTP/1.1 101") {
            return Err(io::Error::other("devtools refused the websocket upgrade"));
        }
        stream.set_read_timeout(Some(Duration::from_millis(100)))?;
        let mask_seed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0x5eed_1234, |d| d.subsec_nanos());
        Ok(Self {
            stream,
            buf: Vec::new(),
            partial: Vec::new(),
            mask_seed,
        })
    }

    pub(crate) fn send_text(&mut self, text: &str) -> io::Result<()> {
        self.send_frame(0x1, text.as_bytes())
    }

    fn send_frame(&mut self, opcode: u8, payload: &[u8]) -> io::Result<()> {
        self.mask_seed = self
            .mask_seed
            .wrapping_mul(1_664_525)
            .wrapping_add(1_013_904_223);
        let mask = self.mask_seed.to_be_bytes();
        let mut frame = Vec::with_capacity(payload.len() + 14);
        frame.push(0x80 | opcode);
        let len = payload.len();
        if len < 126 {
            frame.push(0x80 | u8::try_from(len).unwrap_or(0));
        } else if let Ok(short) = u16::try_from(len) {
            frame.push(0x80 | 0x7E);
            frame.extend_from_slice(&short.to_be_bytes());
        } else {
            frame.push(0x80 | 0x7F);
            frame.extend_from_slice(&u64::try_from(len).unwrap_or(0).to_be_bytes());
        }
        frame.extend_from_slice(&mask);
        frame.extend(
            payload
                .iter()
                .zip(mask.iter().cycle())
                .map(|(byte, key)| byte ^ key),
        );
        self.stream.write_all(&frame)
    }

    /// Next complete text message, or `None` when nothing arrived within the
    /// short read timeout.
    pub(crate) fn poll_text(&mut self) -> io::Result<Option<String>> {
        loop {
            if let Some((fin, opcode, payload)) = self.take_frame()? {
                match opcode {
                    0x0..=0x2 => {
                        self.partial.extend_from_slice(&payload);
                        if self.partial.len() > MAX_MESSAGE_BYTES {
                            return Err(io::Error::other("devtools message too large"));
                        }
                        if fin {
                            let msg = String::from_utf8_lossy(&self.partial).into_owned();
                            self.partial.clear();
                            return Ok(Some(msg));
                        }
                    }
                    0x8 => return Err(io::Error::new(io::ErrorKind::ConnectionAborted, "closed")),
                    0x9 => self.send_frame(0xA, &payload)?,
                    _ => {}
                }
                continue;
            }
            let mut chunk = [0_u8; 16 * 1024];
            match self.stream.read(&mut chunk) {
                Ok(0) => {
                    return Err(io::Error::new(
                        io::ErrorKind::ConnectionAborted,
                        "devtools closed",
                    ));
                }
                Ok(n) => self
                    .buf
                    .extend_from_slice(chunk.get(..n).unwrap_or_default()),
                Err(err)
                    if matches!(
                        err.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) =>
                {
                    return Ok(None);
                }
                Err(err) => return Err(err),
            }
        }
    }

    fn take_frame(&mut self) -> io::Result<Option<(bool, u8, Vec<u8>)>> {
        let Some((first, second)) = self.buf.first().zip(self.buf.get(1)) else {
            return Ok(None);
        };
        let fin = first & 0x80 != 0;
        let opcode = first & 0x0F;
        let masked = second & 0x80 != 0;
        let (len, mut offset) = match second & 0x7F {
            126 => match self.buf.get(2..4).and_then(|b| <[u8; 2]>::try_from(b).ok()) {
                Some(b) => (u64::from(u16::from_be_bytes(b)), 4),
                None => return Ok(None),
            },
            127 => match self
                .buf
                .get(2..10)
                .and_then(|b| <[u8; 8]>::try_from(b).ok())
            {
                Some(b) => (u64::from_be_bytes(b), 10),
                None => return Ok(None),
            },
            short => (u64::from(short), 2),
        };
        let len = usize::try_from(len).map_err(|_| io::Error::other("frame too large"))?;
        if len > MAX_MESSAGE_BYTES {
            return Err(io::Error::other("frame too large"));
        }
        let mask = if masked {
            let Some(key) = self
                .buf
                .get(offset..offset + 4)
                .and_then(|m| <[u8; 4]>::try_from(m).ok())
            else {
                return Ok(None);
            };
            offset += 4;
            Some(key)
        } else {
            None
        };
        let Some(body) = self.buf.get(offset..offset + len) else {
            return Ok(None);
        };
        let mut payload = body.to_vec();
        if let Some(key) = mask {
            for (byte, k) in payload.iter_mut().zip(key.iter().cycle()) {
                *byte ^= k;
            }
        }
        self.buf.drain(..offset + len);
        Ok(Some((fin, opcode, payload)))
    }
}
