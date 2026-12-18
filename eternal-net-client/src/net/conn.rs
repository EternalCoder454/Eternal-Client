//! A Minecraft protocol connection over either transport, TCP or the
//! in-process pipe to an integrated server: the stream, the read buffer and
//! encryption around `frame`'s frames.
//!
//! There is no connection phase here. A packet is already encoded for its
//! phase, so a mid-session reconfiguration is ordinary calls on one object.

use std::io::{self, Cursor};

use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _, ReadHalf, SimplexStream, WriteHalf};
use tokio::net::TcpStream;

use super::crypt::{self, Decryptor, Encryptor};
use super::frame::{self, FrameError};
use super::stream::{NetReader, NetWriter};

/// How much one read takes off the stream.
const READ_CHUNK: usize = 64 * 1024;

pub struct RawReader {
    stream: NetReader,
    /// Accumulates wire bytes until they contain a whole frame; a single read
    /// can carry part of a packet, or several.
    buffer: Cursor<Vec<u8>>,
    /// Where a read lands before it joins `buffer`, so one dropped halfway
    /// (the loops read inside `select!`) leaves `buffer` as it was.
    chunk: Box<[u8]>,
    compression_threshold: Option<u32>,
    dec_cipher: Option<Decryptor>,
    /// Eternal: how long the server may send nothing before the connection
    /// counts as lost (vanilla `Connection.connectToServer`'s
    /// `ReadTimeoutHandler(30)`); none for the in-memory link, as vanilla's
    /// local connection has none.
    idle_limit: Option<std::time::Duration>,
    /// When bytes last arrived. A deadline rather than a timer per read:
    /// the loops rebuild the read in `select!` on every chat tick.
    last_data: tokio::time::Instant,
}

/// Vanilla's read timeout for a server connection.
const READ_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

pub struct RawWriter {
    stream: NetWriter,
    compression_threshold: Option<u32>,
    enc_cipher: Option<Encryptor>,
    /// Eternal: encoded, encrypted frames [`RawWriter::queue`]d and not yet on
    /// the socket. The cipher is a stream, so queueing in order and sending
    /// once is the same bytes as sending each.
    pending: Vec<u8>,
}

/// Held as two fields rather than behind accessors so the game loop can read
/// and write in one `select!` on disjoint borrows.
pub struct Conn {
    /// Translation state owned by this connection; absent for native sessions.
    pub translation: Option<std::sync::Arc<super::translate::TranslationSession>>,
    /// Eternal: what the server stored; shared with whoever hands it to a
    /// transfer.
    pub cookies: super::cookies::Cookies,
    pub reader: RawReader,
    pub writer: RawWriter,
}

impl RawReader {
    /// Reads one packet, decrypted and decompressed.
    pub async fn read(&mut self) -> Result<Box<[u8]>, FrameError> {
        loop {
            let consumed = self.buffer.position() as usize;
            if let Some((frame, taken)) = frame::split(&self.buffer.get_ref()[consumed..])? {
                let packet = frame::unpack(frame, self.compression_threshold.is_some())?;
                self.buffer.set_position((consumed + taken) as u64);
                self.compact();
                return Ok(packet);
            }
            let read = match self.idle_limit {
                Some(limit) => tokio::time::timeout_at(
                    self.last_data + limit,
                    self.stream.read(&mut self.chunk),
                )
                .await
                .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "Timed out"))??,
                None => self.stream.read(&mut self.chunk).await?,
            };
            self.last_data = tokio::time::Instant::now();
            if read == 0 {
                return Err(FrameError::Closed);
            }
            let received = &mut self.chunk[..read];
            if let Some(cipher) = &mut self.dec_cipher {
                crypt::decrypt(cipher, received);
            }
            self.buffer.get_mut().extend_from_slice(received);
        }
    }

    /// Drops the packets already handed out. A burst rarely ends on a frame
    /// boundary, so a join's chunks would otherwise all stay buffered.
    fn compact(&mut self) {
        /// Below this the buffer isn't worth moving.
        const MIN: usize = 64 * 1024;

        let consumed = self.buffer.position() as usize;
        let bytes = self.buffer.get_mut();
        if consumed == bytes.len() {
            bytes.clear();
            bytes.shrink_to(MIN);
            self.buffer.set_position(0);
            return;
        }
        // Only once the consumed part outweighs the rest, so the moves stay
        // linear in the bytes read.
        if consumed >= MIN && consumed >= bytes.len() - consumed {
            bytes.drain(..consumed);
            bytes.shrink_to(2 * bytes.len().max(MIN));
            self.buffer.set_position(0);
        }
    }
}

impl RawWriter {
    /// Writes one already-encoded packet, compressing and encrypting it, and
    /// everything queued before it. On the socket when this returns; login,
    /// configuration and status use this, since each waits on a reply.
    pub async fn write(&mut self, packet: &[u8]) -> io::Result<()> {
        self.queue(packet)?;
        self.flush().await
    }

    /// Eternal: encodes, compresses and encrypts `packet` onto the end of the
    /// unsent bytes without touching the socket. Whoever queues must
    /// [`flush`](Self::flush) before waiting on anything.
    pub fn queue(&mut self, packet: &[u8]) -> io::Result<()> {
        let start = self.pending.len();
        frame::pack_into(packet, self.compression_threshold, &mut self.pending)
            .map_err(io::Error::other)?;
        if let Some(cipher) = &mut self.enc_cipher {
            crypt::encrypt(cipher, &mut self.pending[start..]);
        }
        Ok(())
    }

    /// Eternal: sends what is queued, in one write.
    pub async fn flush(&mut self) -> io::Result<()> {
        if self.pending.is_empty() {
            return Ok(());
        }
        let sent = self.stream.write_all(&self.pending).await;
        self.pending.clear();
        self.pending.shrink_to(PENDING_KEEP);
        sent
    }

    /// Eternal: queues `first` and whatever else `rx` already holds (up to
    /// [`BATCH_PACKETS`] or [`BATCH_BYTES`], so a flood can't keep the reader
    /// waiting), then flushes once. It never waits for more: when `rx` is
    /// empty the batch is sent at that moment, so a lone packet leaves
    /// straight away.
    pub async fn queue_ready<T, E: From<io::Error>>(
        &mut self,
        first: T,
        rx: &mut tokio::sync::mpsc::UnboundedReceiver<T>,
        mut queue: impl FnMut(&mut Self, T) -> Result<(), E>,
    ) -> Result<(), E> {
        queue(self, first)?;
        let mut packets = 1;
        while packets < BATCH_PACKETS && self.pending.len() < BATCH_BYTES {
            let Ok(next) = rx.try_recv() else { break };
            queue(self, next)?;
            packets += 1;
        }
        Ok(self.flush().await?)
    }
}

/// Most packets one batch holds.
const BATCH_PACKETS: usize = 256;
/// Unsent bytes past which a batch stops taking more.
const BATCH_BYTES: usize = 48 * 1024;
/// Capacity the unsent buffer keeps between batches.
const PENDING_KEEP: usize = 64 * 1024;

/// One side of an in-process connection.
pub struct MemoryEnd {
    pub rx: ReadHalf<SimplexStream>,
    pub tx: WriteHalf<SimplexStream>,
}

/// Pipes an integrated server and the client to each other, returning the
/// client's end and the server's.
///
/// Two independent pipes rather than a duplex pair, so neither direction waits
/// on a lock held by the other. The client-to-server pipe is oversized because
/// the game loop writes from the task that reads (see the TODO in `game_loop`).
#[allow(dead_code, reason = "only a singleplayer build opens a world")]
pub fn memory_pipes() -> (MemoryEnd, MemoryEnd) {
    const TO_CLIENT: usize = 1024 * 1024;
    const TO_SERVER: usize = 256 * 1024;

    let (client_rx, server_tx) = tokio::io::simplex(TO_CLIENT);
    let (server_rx, client_tx) = tokio::io::simplex(TO_SERVER);
    (
        MemoryEnd {
            rx: client_rx,
            tx: client_tx,
        },
        MemoryEnd {
            rx: server_rx,
            tx: server_tx,
        },
    )
}

impl Conn {
    pub fn is_encrypted(&self) -> bool {
        self.writer.enc_cipher.is_some()
    }

    pub fn from_tcp(stream: TcpStream) -> Self {
        let (read, write) = stream.into_split();
        let mut conn = Self::new(NetReader::Tcp(read), NetWriter::Tcp(write));
        conn.reader.idle_limit = Some(READ_TIMEOUT);
        conn
    }

    pub fn from_memory(end: MemoryEnd) -> Self {
        Self::new(NetReader::Memory(end.rx), NetWriter::Memory(end.tx))
    }

    fn new(stream_in: NetReader, stream_out: NetWriter) -> Self {
        Self {
            translation: None,
            cookies: Default::default(),
            reader: RawReader {
                stream: stream_in,
                buffer: Cursor::new(Vec::new()),
                chunk: vec![0; READ_CHUNK].into(),
                compression_threshold: None,
                dec_cipher: None,
                idle_limit: None,
                last_data: tokio::time::Instant::now(),
            },
            writer: RawWriter {
                stream: stream_out,
                compression_threshold: None,
                enc_cipher: None,
                pending: Vec::new(),
            },
        }
    }

    /// A negative threshold disables compression, per the wire format.
    pub fn set_compression_threshold(&mut self, threshold: i32) {
        let threshold = u32::try_from(threshold).ok();
        self.reader.compression_threshold = threshold;
        self.writer.compression_threshold = threshold;
    }

    /// 26.4 turns each direction's compression on at its own moment: inbound
    /// on `login_finished`, outbound once `login_acknowledged` has gone out.
    pub fn set_inbound_compression(&mut self, threshold: i32) {
        self.reader.compression_threshold = u32::try_from(threshold).ok();
    }

    pub fn set_outbound_compression(&mut self, threshold: i32) {
        self.writer.compression_threshold = u32::try_from(threshold).ok();
    }

    /// 26.4's inbound stream (`session_keys`), armed on `apply_options`
    /// before anything after it is read.
    pub fn set_inbound_stream(&mut self, keys: &super::session_keys::StreamKeys) {
        self.reader.dec_cipher = Some(crypt::stream_ciphers(keys).1);
    }

    /// 26.4's outbound stream, armed once `options_applied`, the last
    /// plaintext frame, has been written.
    pub fn set_outbound_stream(&mut self, keys: &super::session_keys::StreamKeys) {
        self.writer.enc_cipher = Some(crypt::stream_ciphers(keys).0);
    }

    /// Arms both directions. The caller must have flushed the key packet first:
    /// it is the last plaintext frame.
    pub fn set_encryption_key(&mut self, key: [u8; 16]) {
        let (enc_cipher, dec_cipher) = crypt::ciphers(&key);
        self.reader.dec_cipher = Some(dec_cipher);
        self.writer.enc_cipher = Some(enc_cipher);
    }
}

#[cfg(test)]
mod tests {
    use pomme_protocol::status::{encode_ping_request as ping, encode_status_request};

    use super::*;

    /// Two connections joined by a pipe in each direction.
    fn pipe_pair() -> (Conn, Conn) {
        let (client, server) = memory_pipes();
        (Conn::from_memory(client), Conn::from_memory(server))
    }

    /// A connection plus the peer's raw ends of its two pipes.
    fn conn_and_wire() -> (Conn, ReadHalf<SimplexStream>, WriteHalf<SimplexStream>) {
        let (client, server) = memory_pipes();
        (Conn::from_memory(client), server.rx, server.tx)
    }

    #[test]
    fn compacting_drops_the_frames_already_read() {
        let (mut conn, ..) = conn_and_wire();
        let reader = &mut conn.reader;
        let unread = [7u8; 10];
        let read = 1 << 20;

        reader.buffer = Cursor::new([vec![0; read], unread.to_vec()].concat());
        reader.buffer.set_position(read as u64);
        reader.compact();
        assert_eq!(reader.buffer.position(), 0);
        assert_eq!(reader.buffer.get_ref()[..], unread);
        assert!(reader.buffer.get_ref().capacity() < read);

        // Too little read to be worth moving the rest.
        reader.buffer = Cursor::new(vec![0; read]);
        reader.buffer.set_position(1000);
        reader.compact();
        assert_eq!(reader.buffer.position(), 1000);
    }

    /// Everything a connection's writer has put on the wire, read until the
    /// pipe goes quiet.
    async fn wire_bytes(mut rx: ReadHalf<SimplexStream>) -> Vec<u8> {
        let mut bytes = Vec::new();
        let mut buf = [0u8; 4096];
        while let Ok(Ok(n)) =
            tokio::time::timeout(std::time::Duration::from_millis(100), rx.read(&mut buf)).await
        {
            if n == 0 {
                break;
            }
            bytes.extend_from_slice(&buf[..n]);
        }
        bytes
    }

    /// Queueing a run of packets and flushing once is the same byte stream as
    /// writing each, with and without compression and encryption.
    #[tokio::test]
    async fn batching_leaves_the_byte_stream_unchanged() {
        let big: Vec<u8> = (0..5000u32).map(|i| (i % 13) as u8).collect();
        let packets: Vec<Vec<u8>> = vec![
            ping(1),
            big.clone(),
            ping(2),
            vec![9; 300],
            ping(3),
            big[..700].to_vec(),
        ];
        for threshold in [None, Some(256), Some(1)] {
            for encrypted in [false, true] {
                let mut streams = Vec::new();
                for batched in [false, true] {
                    let (mut conn, rx, _tx) = conn_and_wire();
                    if let Some(threshold) = threshold {
                        conn.set_outbound_compression(threshold);
                    }
                    // Plaintext first, as the key packet is, then the stream.
                    conn.writer.write(&ping(0)).await.unwrap();
                    if encrypted {
                        conn.set_encryption_key([5; 16]);
                    }
                    for packet in &packets {
                        if batched {
                            conn.writer.queue(packet).unwrap();
                        } else {
                            conn.writer.write(packet).await.unwrap();
                        }
                    }
                    conn.writer.flush().await.unwrap();
                    streams.push(wire_bytes(rx).await);
                }
                assert_eq!(
                    streams[0], streams[1],
                    "threshold {threshold:?}, encrypted {encrypted}"
                );
            }
        }
    }

    /// A packet alone in the queue is on the wire at once, not held for a
    /// timer or a companion; a backlog goes out as one batch.
    #[tokio::test]
    async fn a_lone_packet_is_flushed_without_waiting() {
        let (mut conn, mut wire_rx, _peer_tx) = conn_and_wire();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Vec<u8>>();
        let queue = |w: &mut RawWriter, p: Vec<u8>| -> io::Result<()> { w.queue(&p) };

        let started = std::time::Instant::now();
        conn.writer
            .queue_ready(ping(4), &mut rx, queue)
            .await
            .unwrap();
        let mut got = [0u8; 10];
        tokio::time::timeout(
            std::time::Duration::from_millis(500),
            wire_rx.read_exact(&mut got),
        )
        .await
        .expect("the packet was sent")
        .unwrap();
        assert!(started.elapsed() < std::time::Duration::from_millis(250));
        assert_eq!(got[1..], ping(4));

        for n in 1..=3 {
            tx.send(ping(n)).unwrap();
        }
        let first = rx.recv().await.unwrap();
        conn.writer
            .queue_ready(first, &mut rx, queue)
            .await
            .unwrap();
        assert!(conn.writer.pending.is_empty());
        let mut got = [0u8; 30];
        wire_rx.read_exact(&mut got).await.unwrap();
        for (n, chunk) in got.chunks(10).enumerate() {
            assert_eq!(chunk[1..], ping(n as i64 + 1));
        }
    }

    async fn recv(conn: &mut Conn) -> Vec<u8> {
        conn.reader.read().await.unwrap().into_vec()
    }

    #[tokio::test]
    async fn round_trips_at_every_compression_setting() {
        // A ping is 9 bytes on the wire, so 256 takes the store-uncompressed
        // branch and 1 the deflate branch. A negative threshold disables
        // compression, as does never setting one.
        for threshold in [None, Some(-1), Some(256), Some(1)] {
            let (mut a, mut b) = pipe_pair();
            if let Some(threshold) = threshold {
                a.set_compression_threshold(threshold);
                b.set_compression_threshold(threshold);
            }
            a.writer.write(&ping(7)).await.unwrap();
            assert_eq!(recv(&mut b).await, ping(7), "threshold {threshold:?}");
        }
    }

    #[tokio::test]
    async fn round_trips_encrypted() {
        let (mut a, mut b) = pipe_pair();
        let key = [7u8; 16];
        a.set_encryption_key(key);
        b.set_encryption_key(key);
        // Two packets: the stream cipher must stay in step across frames.
        a.writer.write(&ping(1)).await.unwrap();
        a.writer.write(&ping(2)).await.unwrap();
        assert_eq!(recv(&mut b).await, ping(1));
        assert_eq!(recv(&mut b).await, ping(2));
    }

    #[tokio::test]
    async fn frame_is_length_then_id() {
        let (mut conn, mut wire_rx, _peer_tx) = conn_and_wire();
        conn.writer.write(&encode_status_request()).await.unwrap();

        let mut frame = [0u8; 2];
        wire_rx.read_exact(&mut frame).await.unwrap();
        assert_eq!(frame, [0x01, 0x00], "one byte of payload, packet id zero");
    }

    /// A server that sends nothing for the read timeout ends the connection,
    /// even though the loops keep dropping and rebuilding the read.
    #[tokio::test]
    async fn a_silent_server_times_out() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let (client, server) = tokio::join!(TcpStream::connect(address), listener.accept());
        let _server = server.unwrap();
        let mut conn = Conn::from_tcp(client.unwrap());
        conn.reader.idle_limit = Some(std::time::Duration::from_millis(200));
        let started = std::time::Instant::now();
        // As `select!` does on each chat tick: many short reads given up.
        for _ in 0..5 {
            let _ = tokio::time::timeout(std::time::Duration::from_millis(20), conn.reader.read())
                .await;
        }
        let error = conn.reader.read().await.unwrap_err();
        assert!(error.to_string().contains("Timed out"), "{error}");
        let waited = started.elapsed();
        assert!(
            waited < std::time::Duration::from_millis(1000),
            "the deadline restarted with each read: {waited:?}"
        );
    }

    /// The loops read inside `select!`, which drops a read that another
    /// branch beats; what it had taken off the stream must still be there.
    #[tokio::test]
    async fn a_dropped_read_loses_nothing() {
        let (mut conn, _wire_rx, mut peer_tx) = conn_and_wire();
        async fn dropped(conn: &mut Conn) {
            let read = conn.reader.read();
            let timed_out = tokio::time::timeout(std::time::Duration::from_millis(20), read).await;
            assert!(timed_out.is_err(), "a whole frame arrived");
        }

        dropped(&mut conn).await;
        peer_tx.write_all(&[0x09, 0x01, 0, 0]).await.unwrap();
        dropped(&mut conn).await;
        peer_tx.write_all(&[0, 0, 0, 0, 0, 7]).await.unwrap();
        assert_eq!(recv(&mut conn).await, ping(7));
    }

    /// A read can deliver part of a frame, or several frames at once.
    #[tokio::test]
    async fn frames_split_across_reads_reassemble() {
        let (mut conn, _wire_rx, mut peer_tx) = conn_and_wire();
        for chunk in [&[0x01u8][..], &[0x00, 0x01][..], &[0x00][..]] {
            peer_tx.write_all(chunk).await.unwrap();
        }

        for _ in 0..2 {
            assert_eq!(recv(&mut conn).await, encode_status_request());
        }
    }
}
