//! Async Source-RCON client tuned for Factorio 2.x.
//!
//! Frame format (little-endian):
//! `int32 size | int32 id | int32 type | body (UTF-8) | 0x00 0x00`

use std::sync::atomic::{AtomicI32, AtomicU64, Ordering};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::Mutex;
use tokio::time::{Instant, timeout, timeout_at};

use crate::error::{Error, Result};

pub const AUTH: i32 = 3;
pub const EXEC: i32 = 2;
pub const AUTH_RESPONSE: i32 = 2;
pub const RESPONSE: i32 = 0;

/// Max send / receive packet size (64 MiB).
pub const MAX_PACKET: usize = 64 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Packet {
    pub id: i32,
    pub ptype: i32,
    pub body: Vec<u8>,
}

impl Packet {
    pub fn new(id: i32, ptype: i32, body: Vec<u8>) -> Self {
        Self { id, ptype, body }
    }

    pub fn encode(&self) -> Result<Vec<u8>> {
        let payload_len = 8usize
            .checked_add(self.body.len())
            .and_then(|n| n.checked_add(2))
            .ok_or_else(|| Error::Rcon("RCON packet size overflow".into()))?;
        let total_len = payload_len + 4;
        if total_len > MAX_PACKET {
            return Err(Error::Rcon(format!(
                "RCON command too large ({total_len} bytes > {MAX_PACKET}); use chunked upload"
            )));
        }
        let mut buf = Vec::with_capacity(total_len);
        buf.extend_from_slice(&(payload_len as i32).to_le_bytes());
        buf.extend_from_slice(&self.id.to_le_bytes());
        buf.extend_from_slice(&self.ptype.to_le_bytes());
        buf.extend_from_slice(&self.body);
        buf.extend_from_slice(&[0u8, 0u8]);
        Ok(buf)
    }
}

/// Drop guard that closes/drops the TCP stream if an in-flight async operation is cancelled
/// before it completes cleanly.
struct ConnectionState {
    stream: Option<TcpStream>,
}

pub struct RconClient {
    host: String,
    port: u16,
    password: String,
    timeout: Duration,
    connect_timeout: Duration,
    state: Mutex<ConnectionState>,
    next_id: AtomicI32,
    connect_count: AtomicU64,
}

impl RconClient {
    pub fn new(
        host: impl Into<String>,
        port: u16,
        password: impl Into<String>,
        cmd_timeout: Duration,
    ) -> Self {
        Self {
            host: host.into(),
            port,
            password: password.into(),
            timeout: cmd_timeout,
            connect_timeout: Duration::from_secs(5),
            state: Mutex::new(ConnectionState { stream: None }),
            next_id: AtomicI32::new(1),
            connect_count: AtomicU64::new(0),
        }
    }

    pub fn with_connect_timeout(mut self, connect_timeout: Duration) -> Self {
        self.connect_timeout = connect_timeout;
        self
    }

    pub fn host(&self) -> &str {
        &self.host
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn connect_count(&self) -> u64 {
        self.connect_count.load(Ordering::Acquire)
    }

    fn alloc_id(&self) -> i32 {
        loop {
            let cur = self.next_id.load(Ordering::Relaxed);
            let next = if cur >= 0x7FFF_FFFE { 1 } else { cur + 1 };
            if self
                .next_id
                .compare_exchange(cur, next, Ordering::Relaxed, Ordering::Relaxed)
                .is_ok()
            {
                return cur;
            }
        }
    }

    async fn read_packet(stream: &mut TcpStream) -> Result<Packet> {
        let mut header = [0u8; 4];
        stream.read_exact(&mut header).await.map_err(|e| {
            Error::Rcon(format!("RCON read error: {e}"))
        })?;
        let size = i32::from_le_bytes(header);
        if size < 10 || (size as usize) > MAX_PACKET {
            return Err(Error::Rcon(format!("invalid RCON packet size {size}")));
        }
        let mut data = vec![0u8; size as usize];
        stream.read_exact(&mut data).await.map_err(|e| {
            Error::Rcon(format!("RCON body read error: {e}"))
        })?;
        let id = i32::from_le_bytes([data[0], data[1], data[2], data[3]]);
        let ptype = i32::from_le_bytes([data[4], data[5], data[6], data[7]]);
        let body = data[8..data.len() - 2].to_vec();
        Ok(Packet { id, ptype, body })
    }

    async fn send_packet(stream: &mut TcpStream, pkt: &Packet) -> Result<()> {
        let raw = pkt.encode()?;
        stream
            .write_all(&raw)
            .await
            .map_err(|e| Error::Rcon(format!("RCON write error: {e}")))?;
        stream
            .flush()
            .await
            .map_err(|e| Error::Rcon(format!("RCON flush error: {e}")))?;
        Ok(())
    }

    fn is_eof(stream: &TcpStream) -> bool {
        let mut buf = [0u8; 1];
        match stream.try_read(&mut buf) {
            Ok(0) => true,
            Ok(_) => false,
            Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => false,
            Err(_) => true,
        }
    }

    async fn connect_locked(&self, st: &mut ConnectionState) -> Result<()> {
        st.stream = None;
        let deadline = Instant::now() + self.connect_timeout;
        let addr = format!("{}:{}", self.host, self.port);
        let mut stream = timeout(self.connect_timeout, TcpStream::connect(&addr))
            .await
            .map_err(|_| {
                Error::Rcon(format!(
                    "cannot connect to Factorio RCON at {addr}: timed out. \
                     Start Factorio with --rcon-port/--rcon-password (headless server, or host a multiplayer game)."
                ))
            })?
            .map_err(|e| {
                Error::Rcon(format!(
                    "cannot connect to Factorio RCON at {addr}: {e}. \
                     Start Factorio with --rcon-port/--rcon-password (headless server, or host a multiplayer game)."
                ))
            })?;
        let _ = stream.set_nodelay(true);

        let auth_id = self.alloc_id();
        let auth_pkt = Packet::new(auth_id, AUTH, self.password.as_bytes().to_vec());
        timeout_at(deadline, Self::send_packet(&mut stream, &auth_pkt))
            .await
            .map_err(|_| Error::Rcon(format!("RCON auth send timed out at {addr}")))??;

        loop {
            let pkt = timeout_at(deadline, Self::read_packet(&mut stream))
                .await
                .map_err(|_| Error::Rcon(format!("RCON auth timed out at {addr}")))??;
            if pkt.ptype == AUTH_RESPONSE {
                if pkt.id == -1 {
                    return Err(Error::RconAuth(
                        "RCON authentication failed (wrong password)".into(),
                    ));
                }
                if pkt.id == auth_id {
                    self.connect_count.fetch_add(1, Ordering::Release);
                    st.stream = Some(stream);
                    return Ok(());
                }
            }
            // Some servers send an empty RESPONSE_VALUE first; ignore it.
        }
    }

    pub async fn connect(&self) -> Result<()> {
        let mut st = self.state.lock().await;
        self.connect_locked(&mut st).await
    }

    pub async fn close(&self) {
        let mut st = self.state.lock().await;
        if let Some(mut s) = st.stream.take() {
            let _ = s.shutdown().await;
        }
    }

    /// Execute a console command and return its response text.
    ///
    /// Cancellation-safe: takes ownership of the `TcpStream` while in flight and only
    /// puts it back if the full request+response completes cleanly. If the future is
    /// cancelled, times out, or hits framing/IO errors, the socket is dropped immediately
    /// so subsequent commands never see stale bytes.
    pub async fn execute(&self, command: &str, cmd_timeout: Option<Duration>) -> Result<String> {
        let effective = cmd_timeout.unwrap_or(self.timeout);
        let mut st = self.state.lock().await;

        // Reconnect before sending if the previous socket saw EOF (e.g. server restart).
        // Never blindly re-send after a send failure (the command may already have run).
        if let Some(ref s) = st.stream
            && Self::is_eof(s)
        {
            st.stream = None;
        }
        if st.stream.is_none() {
            self.connect_locked(&mut st).await?;
        }

        // Take the stream out of `st` so dropping this future drops the socket cleanly!
        let mut stream = st.stream.take().expect("stream connected");
        let cid = self.alloc_id();
        let pkt = Packet::new(cid, EXEC, command.as_bytes().to_vec());
        let deadline = Instant::now() + effective;

        let res = async {
            timeout_at(deadline, Self::send_packet(&mut stream, &pkt))
                .await
                .map_err(|_| {
                    Error::Rcon(format!(
                        "RCON command timed out after {:.1}s",
                        effective.as_secs_f64()
                    ))
                })??;
            loop {
                let reply = timeout_at(deadline, Self::read_packet(&mut stream))
                    .await
                    .map_err(|_| {
                        Error::Rcon(format!(
                            "RCON command timed out after {:.1}s",
                            effective.as_secs_f64()
                        ))
                    })??;
                if reply.id == cid && reply.ptype == RESPONSE {
                    return Ok(String::from_utf8_lossy(&reply.body).into_owned());
                }
                // Stale response from an earlier request: skip it.
            }
        }
        .await;

        match res {
            Ok(out) => {
                st.stream = Some(stream);
                Ok(out)
            }
            Err(e) => {
                let _ = stream.shutdown().await;
                Err(e)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;

    async fn read_frame(s: &mut TcpStream) -> Packet {
        RconClient::read_packet(s).await.unwrap()
    }

    async fn write_frame(s: &mut TcpStream, p: &Packet) {
        RconClient::send_packet(s, p).await.unwrap();
    }

    #[tokio::test]
    async fn rcon_auth_and_execute() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (mut s, _) = listener.accept().await.unwrap();
            let auth = read_frame(&mut s).await;
            assert_eq!(auth.ptype, AUTH);
            assert_eq!(auth.body, b"secret");
            write_frame(&mut s, &Packet::new(auth.id, AUTH_RESPONSE, vec![])).await;
            let cmd = read_frame(&mut s).await;
            assert_eq!(cmd.ptype, EXEC);
            assert_eq!(cmd.body, b"/sc rcon.print(1)");
            write_frame(&mut s, &Packet::new(cmd.id, RESPONSE, b"1\n".to_vec())).await;
        });

        let client = RconClient::new("127.0.0.1", port, "secret", Duration::from_secs(5));
        let out = client.execute("/sc rcon.print(1)", None).await.unwrap();
        assert_eq!(out, "1\n");
        assert_eq!(client.connect_count(), 1);
    }

    #[tokio::test]
    async fn rcon_wrong_password() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (mut s, _) = listener.accept().await.unwrap();
            let _ = read_frame(&mut s).await;
            write_frame(&mut s, &Packet::new(-1, AUTH_RESPONSE, vec![])).await;
        });
        let client = RconClient::new("127.0.0.1", port, "bad", Duration::from_secs(5));
        let err = client.execute("hi", None).await.unwrap_err();
        assert!(matches!(err, Error::RconAuth(_)));
    }

    #[tokio::test]
    async fn rcon_total_deadline_with_stray_packets() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (mut s, _) = listener.accept().await.unwrap();
            let auth = read_frame(&mut s).await;
            write_frame(&mut s, &Packet::new(auth.id, AUTH_RESPONSE, vec![])).await;
            let cmd = read_frame(&mut s).await;
            for _ in 0..20 {
                let _ = RconClient::send_packet(&mut s, &Packet::new(cmd.id + 99, RESPONSE, b"noise".to_vec())).await;
                tokio::time::sleep(Duration::from_millis(30)).await;
            }
        });
        let client = RconClient::new("127.0.0.1", port, "pw", Duration::from_millis(200));
        let start = Instant::now();
        let err = client.execute("cmd", None).await.unwrap_err();
        assert!(err.to_string().contains("timed out"));
        assert!(start.elapsed() < Duration::from_millis(600));
    }
}
