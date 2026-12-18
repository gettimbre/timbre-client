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
        Self::over(stream)
    }

    /// Frame messages over a stream that finished the upgrade handshake.
    fn over(stream: TcpStream) -> io::Result<Self> {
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

#[cfg(test)]
pub(crate) mod tests {
    use super::WsClient;
    use std::io::{self, Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::time::Duration;

    fn pair() -> (WsClient, TcpStream) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (server, _) = listener.accept().unwrap();
        server
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        (WsClient::over(client).unwrap(), server)
    }

    pub(crate) fn frame(fin: bool, opcode: u8, payload: &[u8]) -> Vec<u8> {
        let mut out = vec![if fin { 0x80 | opcode } else { opcode }];
        match payload.len() {
            n if n < 126 => out.push(u8::try_from(n).unwrap()),
            n if u16::try_from(n).is_ok() => {
                out.push(126);
                out.extend_from_slice(&u16::try_from(n).unwrap().to_be_bytes());
            }
            n => {
                out.push(127);
                out.extend_from_slice(&u64::try_from(n).unwrap().to_be_bytes());
            }
        }
        out.extend_from_slice(payload);
        out
    }

    pub(crate) fn read_client_frame(server: &mut TcpStream) -> (u8, Vec<u8>) {
        let mut head = [0_u8; 2];
        server.read_exact(&mut head).unwrap();
        assert_eq!(head[1] & 0x80, 0x80, "client frames are masked");
        let len = match head[1] & 0x7F {
            126 => {
                let mut b = [0_u8; 2];
                server.read_exact(&mut b).unwrap();
                usize::from(u16::from_be_bytes(b))
            }
            n => usize::from(n),
        };
        let mut mask = [0_u8; 4];
        server.read_exact(&mut mask).unwrap();
        let mut body = vec![0_u8; len];
        server.read_exact(&mut body).unwrap();
        for (byte, key) in body.iter_mut().zip(mask.iter().cycle()) {
            *byte ^= key;
        }
        (head[0], body)
    }

    fn next_text(ws: &mut WsClient) -> io::Result<String> {
        for _ in 0..50 {
            if let Some(text) = ws.poll_text()? {
                return Ok(text);
            }
        }
        Err(io::Error::other("no message"))
    }

    #[test]
    fn short_extended_and_fragmented_text_frames_decode() {
        let (mut ws, mut server) = pair();
        server.write_all(&frame(true, 0x1, b"hello")).unwrap();
        assert_eq!(next_text(&mut ws).unwrap(), "hello");

        let long = "x".repeat(300);
        server
            .write_all(&frame(true, 0x1, long.as_bytes()))
            .unwrap();
        assert_eq!(next_text(&mut ws).unwrap(), long);

        // Larger than a socket send buffer: the write must not wait on the reader.
        let big = frame(true, 0x1, "y".repeat(70_000).as_bytes());
        let mut writer = server.try_clone().unwrap();
        let sent = std::thread::spawn(move || writer.write_all(&big));
        assert_eq!(next_text(&mut ws).unwrap().len(), 70_000);
        sent.join().unwrap().unwrap();

        server.write_all(&frame(false, 0x1, b"par")).unwrap();
        server.write_all(&frame(true, 0x0, b"ts")).unwrap();
        assert_eq!(next_text(&mut ws).unwrap(), "parts");
    }

    #[test]
    fn a_frame_split_across_reads_waits_for_its_tail() {
        let (mut ws, mut server) = pair();
        let bytes = frame(true, 0x1, b"split");
        server.write_all(bytes.get(..3).unwrap()).unwrap();
        server.flush().unwrap();
        assert_eq!(ws.poll_text().unwrap(), None);
        server.write_all(bytes.get(3..).unwrap()).unwrap();
        assert_eq!(next_text(&mut ws).unwrap(), "split");
    }

    #[test]
    fn ping_is_answered_with_a_masked_pong_and_text_goes_out_masked() {
        let (mut ws, mut server) = pair();
        server.write_all(&frame(true, 0x9, b"beat")).unwrap();
        server.write_all(&frame(true, 0x1, b"after")).unwrap();
        assert_eq!(next_text(&mut ws).unwrap(), "after");
        assert_eq!(read_client_frame(&mut server), (0x8A, b"beat".to_vec()));

        let msg = "m".repeat(200);
        ws.send_text(&msg).unwrap();
        assert_eq!(read_client_frame(&mut server), (0x81, msg.into_bytes()));
    }

    #[test]
    fn close_frame_and_eof_end_the_session() {
        let (mut ws, mut server) = pair();
        server.write_all(&frame(true, 0x8, b"")).unwrap();
        assert!(next_text(&mut ws).is_err());

        let (mut ws, server) = pair();
        drop(server);
        assert!(next_text(&mut ws).is_err());
    }
}
