//! LAN sync between a phone (client) and a computer (server).
//!
//! A session starts with one mode byte and a Noise handshake:
//! - `P` pairing: NNpsk0 with the one-time key from the pairing code. Both sides
//!   then remember each other's long-term public key.
//! - `T` trusted: IK with both long-term keys. The computer only completes the
//!   handshake for phones in its trusted list, so a revoked phone gets no data.
//!
//! Records after the handshake carry a one-byte tag:
//! ```text
//! phone -> Hello                    computer -> Hello | E
//! phone -> O offer | X abort        computer -> N need | R reply | E   (at most twice)
//! phone -> K applied | E
//! phone -> M manifest               computer -> M {assets, want}
//! phone -> W want
//! computer -> F/C files the phone wanted, phone -> F/C files the computer wanted
//! phone -> D done
//! ```
//! A want names a file by hash and the bytes the receiver already holds, so a
//! file cut off by a lost connection continues from there.
use super::{
    Database, Result, devices,
    files::{self, Asset, AssetReport, Incoming, Want},
    sync::{self, Report},
};
#[cfg(desktop)]
use super::sync::Outcome;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    net::{Ipv4Addr, SocketAddrV4},
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
    time::Duration,
};
use tauri::Manager;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpStream, UdpSocket},
    time::timeout,
};

const LIMIT: usize = 64 * 1024 * 1024;
const RECORD: usize = 60 * 1024;
const TAG: usize = 16;
const VERSION: u32 = 2;
const AUTH: &str = "无法验证配对，请检查配对串或重新配对";
const REVOKED: &str = "电脑拒绝连接：本机授权可能已被撤销，或电脑关闭了「允许已配对的手机自动连接」";
const SIZE: &str = "单次同步数据超过 64 MiB";
const TIMEOUT: &str = "同步超时，请检查局域网连接后重试";
const STEP: Duration = Duration::from_secs(120);
pub(super) const GRAPH_MISMATCH: &str = "图谱不一致";

fn network(e: std::io::Error) -> String {
    format!("局域网连接失败，请检查 Wi-Fi、电脑是否开着应用以及防火墙（{e}）")
}

fn parse(code: &str) -> Result<(SocketAddrV4, [u8; 32])> {
    let invalid = "配对串无效，请完整复制电脑上的最新配对串";
    let (addr, key) = code
        .trim()
        .strip_prefix("lsf2:")
        .and_then(|s| s.rsplit_once(':'))
        .ok_or(invalid)?;
    let addr = addr.parse::<SocketAddrV4>().map_err(|_| invalid)?;
    if !local(*addr.ip()) || addr.port() == 0 || key.len() != 43 {
        return Err(invalid.into());
    }
    let key = URL_SAFE_NO_PAD
        .decode(key)
        .map_err(|_| invalid)?
        .try_into()
        .map_err(|_| invalid)?;
    Ok((addr, key))
}

fn local(ip: Ipv4Addr) -> bool {
    ip.is_private() || ip.is_link_local() || ip.is_loopback()
}

enum Mode<'a> {
    Pair(&'a [u8; 32]),
    Trust { local: &'a [u8; 32], remote: Option<&'a [u8; 32]> },
}

struct Channel {
    stream: TcpStream,
    noise: snow::TransportState,
}

impl Channel {
    // Fixed-size handshake messages with empty payloads: NNpsk0 48/48, IK 96/48.
    // The responder checks the initiator's static key before answering.
    async fn open(
        mut stream: TcpStream,
        mode: Mode<'_>,
        client: bool,
        authorize: impl FnOnce(&[u8]) -> bool,
    ) -> Result<Self> {
        let (tag, pattern, first) = match mode {
            Mode::Pair(_) => (b'P', "Noise_NNpsk0_25519_ChaChaPoly_BLAKE2s", 48),
            Mode::Trust { .. } => (b'T', "Noise_IK_25519_ChaChaPoly_BLAKE2s", 96),
        };
        let prologue = [b"logseq-first/lan/2:".as_slice(), &[tag]].concat();
        let mut builder = snow::Builder::new(pattern.parse().map_err(|_| AUTH)?)
            .prologue(&prologue)
            .map_err(|_| AUTH)?;
        builder = match mode {
            Mode::Pair(key) => builder.psk(0, key).map_err(|_| AUTH)?,
            Mode::Trust { local, remote } => {
                let b = builder.local_private_key(local).map_err(|_| AUTH)?;
                match remote {
                    Some(r) => b.remote_public_key(r).map_err(|_| AUTH)?,
                    None => b,
                }
            }
        };
        let mut hs = if client { builder.build_initiator() } else { builder.build_responder() }
            .map_err(|_| AUTH)?;
        let mut frame = [0; 97];
        if client {
            let n = hs.write_message(&[], &mut frame[1..]).map_err(|_| AUTH)?;
            frame[0] = tag;
            stream.write_all(&frame[..n + 1]).await.map_err(network)?;
            stream.read_exact(&mut frame[..48]).await.map_err(|_| AUTH)?;
            hs.read_message(&frame[..48], &mut []).map_err(|_| AUTH)?;
        } else {
            stream.read_exact(&mut frame[..first]).await.map_err(|_| AUTH)?;
            hs.read_message(&frame[..first], &mut []).map_err(|_| AUTH)?;
            if !authorize(hs.get_remote_static().unwrap_or_default()) {
                return Err(AUTH.into());
            }
            let n = hs.write_message(&[], &mut frame).map_err(|_| AUTH)?;
            stream.write_all(&frame[..n]).await.map_err(network)?;
        }
        Ok(Self { stream, noise: hs.into_transport_mode().map_err(|_| AUTH)? })
    }

    // Encrypt the total length before allocating on receive. All remaining
    // record sizes are implicit. Noise authenticates order and direction.
    async fn send(&mut self, data: &[u8]) -> Result<()> {
        if data.len() > LIMIT {
            return Err(SIZE.into());
        }
        let len = (data.len() as u32).to_be_bytes();
        let mut buf = vec![0; RECORD + TAG];
        for chunk in std::iter::once(len.as_slice()).chain(data.chunks(RECORD)) {
            let n = self.noise.write_message(chunk, &mut buf).map_err(|_| AUTH)?;
            self.stream.write_all(&buf[..n]).await.map_err(network)?;
        }
        Ok(())
    }

    async fn receive(&mut self, limit: usize) -> Result<Vec<u8>> {
        let mut header = [0; 4 + TAG];
        self.stream.read_exact(&mut header).await.map_err(network)?;
        let mut len = [0; 4];
        self.noise.read_message(&header, &mut len).map_err(|_| AUTH)?;
        let len = u32::from_be_bytes(len) as usize;
        if len > limit {
            return Err(SIZE.into());
        }
        let mut data = vec![0; len];
        let mut buf = vec![0; RECORD + TAG];
        for chunk in data.chunks_mut(RECORD) {
            let frame = &mut buf[..chunk.len() + TAG];
            self.stream.read_exact(frame).await.map_err(network)?;
            self.noise.read_message(frame, chunk).map_err(|_| AUTH)?;
        }
        Ok(data)
    }

    async fn put(&mut self, tag: u8, body: &[u8]) -> Result<()> {
        let mut data = Vec::with_capacity(body.len() + 1);
        data.push(tag);
        data.extend_from_slice(body);
        timeout(STEP, self.send(&data)).await.map_err(|_| TIMEOUT)?
    }

    async fn put_json<T: Serialize>(&mut self, tag: u8, value: &T) -> Result<()> {
        self.put(tag, &serde_json::to_vec(value).map_err(|e| e.to_string())?).await
    }

    /// Receive one record. `E` records carry the peer's error message.
    async fn take(&mut self, limit: usize) -> Result<(u8, Vec<u8>)> {
        let mut data = timeout(STEP, self.receive(limit + 1)).await.map_err(|_| TIMEOUT)??;
        if data.is_empty() {
            return Err(AUTH.into());
        }
        let tag = data.remove(0);
        if tag == b'E' {
            let text: String = String::from_utf8_lossy(&data).chars().take(300).collect();
            return Err(text);
        }
        Ok((tag, data))
    }

    async fn take_json<T: serde::de::DeserializeOwned>(&mut self, want: u8, limit: usize) -> Result<T> {
        let (tag, body) = self.take(limit).await?;
        if tag != want {
            return Err("同步协议错误，请确认两端版本一致".into());
        }
        serde_json::from_slice(&body).map_err(|_| "同步协议错误，请确认两端版本一致".into())
    }

    async fn fail(&mut self, error: &str) {
        let _ = timeout(Duration::from_secs(5), self.put(b'E', error.as_bytes())).await;
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Hello {
    v: u32,
    id: String,
    name: String,
    public: String,
    graph: String,
    graph_name: Option<String>,
    port: Option<u16>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct AssetOffer {
    assets: Vec<Asset>,
    want: Vec<Want>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Summary {
    pub device: String,
    pub device_name: String,
    pub notes: Report,
    pub assets: AssetReport,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
fn public_key(text: &str) -> Result<[u8; 32]> {
    if text.len() != 64 {
        return Err(AUTH.into());
    }
    let mut out = [0; 32];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&text[i * 2..i * 2 + 2], 16).map_err(|_| AUTH)?;
    }
    Ok(out)
}

/// The app and the tests provide the database the same way.
pub(super) trait Host: Clone + Send + Sync + 'static {
    fn database(&self) -> &Database;
    /// Attachment bytes moved so far in this session, out of `total`.
    fn progress(&self, _done: u64, _total: u64) {}
}
impl Host for tauri::AppHandle {
    fn database(&self) -> &Database {
        self.state::<Database>().inner()
    }
    fn progress(&self, done: u64, total: u64) {
        MOVED[0].store(done, Ordering::Relaxed);
        MOVED[1].store(total, Ordering::Relaxed);
    }
}

/// Bytes moved and expected in the running session; the phone polls this while syncing.
static MOVED: [AtomicU64; 2] = [AtomicU64::new(0), AtomicU64::new(0)];

#[tauri::command]
pub fn lan_progress() -> (u64, u64) {
    (MOVED[0].load(Ordering::Relaxed), MOVED[1].load(Ordering::Relaxed))
}

/// Byte count for one session's file transfers, reported at most every 4 MiB.
struct Meter {
    done: u64,
    total: u64,
    shown: u64,
}
impl Meter {
    fn new(total: u64) -> Self {
        Self { done: 0, total, shown: 0 }
    }
    fn add<H: Host>(&mut self, host: &H, bytes: u64) {
        self.done += bytes;
        if self.done >= self.total || self.done - self.shown >= 4 * 1024 * 1024 {
            self.shown = self.done;
            host.progress(self.done, self.total);
        }
    }
}

fn pending(want: &[Want], files: &[Asset]) -> u64 {
    let files = files::by_sha(files);
    want.iter().filter_map(|w| files.get(w.sha256.as_str()).map(|a| a.size.saturating_sub(w.offset))).sum()
}
impl Host for std::sync::Arc<Database> {
    fn database(&self) -> &Database {
        self
    }
}

async fn blocking<H: Host, T: Send + 'static>(
    host: &H,
    run: impl FnOnce(&Database) -> Result<T> + Send + 'static,
) -> Result<T> {
    let host = host.clone();
    tauri::async_runtime::spawn_blocking(move || run(host.database()))
        .await
        .map_err(|e| e.to_string())?
}

// ---- attachments -----------------------------------------------------------

async fn send_files<H: Host>(
    channel: &mut Channel,
    host: &H,
    graph: i64,
    wanted: &[Want],
    offered: &[Asset],
    meter: &mut Meter,
) -> Result<usize> {
    if wanted.len() > offered.len() {
        return Err("附件请求无效".into());
    }
    let offered = files::by_sha(offered);
    let mut sent = 0;
    for want in wanted {
        let opened = if offered.contains_key(want.sha256.as_str()) {
            let (sha, offset) = (want.sha256.clone(), want.offset);
            blocking(host, move |db| files::open(db, graph, &sha, offset)).await
        } else {
            Err("未提供".into())
        };
        let Ok((asset, mut file)) = opened else {
            channel.put(b'F', b"0").await?;
            continue;
        };
        channel.put(b'F', b"1").await?;
        let mut remaining = asset.size - want.offset;
        while remaining > 0 {
            let chunk = files::read_chunk(&mut file, remaining)?;
            remaining -= chunk.len() as u64;
            channel.put(b'C', &chunk).await?;
            meter.add(host, chunk.len() as u64);
        }
        sent += 1;
    }
    Ok(sent)
}

async fn receive_files<H: Host>(
    channel: &mut Channel,
    host: &H,
    graph: i64,
    want: &[(Asset, u64)],
    report: &mut AssetReport,
    meter: &mut Meter,
) -> Result<()> {
    for (asset, offset) in want {
        let (tag, body) = channel.take(4096).await?;
        if tag != b'F' {
            return Err("同步协议错误，请确认两端版本一致".into());
        }
        if body != b"1" {
            report.skipped += 1;
            continue;
        }
        let mut incoming = Incoming::begin(host.database(), asset, *offset)?;
        while incoming.remaining() > 0 {
            let (tag, chunk) = channel.take(files::CHUNK).await?;
            if tag != b'C' || chunk.is_empty() {
                return Err("同步协议错误，请确认两端版本一致".into());
            }
            incoming.write(&chunk)?;
            meter.add(host, chunk.len() as u64);
        }
        let host = host.clone();
        let committed = tauri::async_runtime::spawn_blocking(move || incoming.commit(host.database(), graph))
            .await
            .map_err(|e| e.to_string())?;
        match committed {
            Ok(()) => report.received += 1,
            Err(_) => report.failed += 1,
        }
    }
    Ok(())
}

// ---- phone side --------------------------------------------------------------

pub(super) enum Target {
    Code(String),
    Device(String),
}

static SYNCING: AtomicBool = AtomicBool::new(false);
struct Busy;
impl Busy {
    fn take() -> Result<Self> {
        if SYNCING.swap(true, Ordering::AcqRel) {
            return Err("正在同步，请稍候".into());
        }
        Ok(Self)
    }
}
impl Drop for Busy {
    fn drop(&mut self) {
        SYNCING.store(false, Ordering::Release);
    }
}

async fn connect(addr: SocketAddrV4, wait: Duration) -> Result<TcpStream> {
    timeout(wait, TcpStream::connect(addr)).await.map_err(|_| TIMEOUT)?.map_err(network)
}

/// Ask computers on this network where the given one listens now.
async fn discover(id: &str, port: u16) -> Option<SocketAddrV4> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).await.ok()?;
    socket.set_broadcast(true).ok()?;
    let probe = [b"LSF?2".as_slice(), id.as_bytes()].concat();
    socket.send_to(&probe, (Ipv4Addr::BROADCAST, port)).await.ok()?;
    let mut buf = [0u8; 64];
    timeout(Duration::from_millis(1500), async {
        loop {
            let (n, from) = socket.recv_from(&mut buf).await.ok()?;
            let std::net::SocketAddr::V4(from) = from else { continue };
            if local(*from.ip()) && n == 5 + 32 + 2 && buf[..5] == *b"LSF!2" && buf[5..37] == *id.as_bytes() {
                let port = u16::from_be_bytes([buf[37], buf[38]]);
                return Some(SocketAddrV4::new(*from.ip(), port));
            }
        }
    })
    .await
    .ok()?
}

/// `videos` lists the computer's videos this phone should download; the phone's
/// own files and all images travel without asking.
pub(super) async fn sync_as_phone<H: Host>(
    host: &H,
    graph: i64,
    target: Target,
    rebind: bool,
    videos: BTreeSet<String>,
) -> Result<Summary> {
    host.progress(0, 0);
    let me = blocking(host, devices::identity).await?;
    let my_graph = blocking(host, move |db| sync::graph_uid(db, graph)).await?;
    let (mut channel, record, address) = match &target {
        Target::Code(code) => {
            let (addr, key) = parse(code)?;
            let stream = connect(addr, Duration::from_secs(10)).await?;
            let channel = timeout(Duration::from_secs(10), Channel::open(stream, Mode::Pair(&key), true, |_| true))
                .await
                .map_err(|_| TIMEOUT)??;
            (channel, None, addr)
        }
        Target::Device(id) => {
            let id = id.clone();
            let record = blocking(host, move |db| devices::find(db, &id))
                .await?
                .filter(|d| d.role == "computer")
                .ok_or("找不到已配对的电脑，请重新配对")?;
            let saved = record.address.as_deref().and_then(|a| a.parse::<SocketAddrV4>().ok());
            let saved = saved.ok_or("缺少电脑地址，请重新配对")?;
            let (stream, addr) = match connect(saved, Duration::from_secs(3)).await {
                Ok(stream) => (stream, saved),
                Err(error) => {
                    let found = discover(&record.id, saved.port()).await.filter(|a| *a != saved);
                    match found {
                        Some(addr) => (connect(addr, Duration::from_secs(3)).await?, addr),
                        None => return Err(error),
                    }
                }
            };
            let mode = Mode::Trust { local: &me.private, remote: Some(&record.public) };
            let channel = timeout(Duration::from_secs(10), Channel::open(stream, mode, true, |_| true))
                .await
                .map_err(|_| TIMEOUT)?
                .map_err(|e| if e == AUTH { REVOKED.to_string() } else { e })?;
            (channel, Some(record), addr)
        }
    };
    let hello = Hello {
        v: VERSION,
        id: me.id.clone(),
        name: me.name.clone(),
        public: hex(&me.public),
        graph: my_graph.clone(),
        graph_name: None,
        port: None,
    };
    channel.put_json(b'H', &hello).await?;
    let pc: Hello = channel.take_json(b'H', 64 * 1024).await.map_err(|e| {
        if e == AUTH && record.is_some() { REVOKED.to_string() } else { e }
    })?;
    let pc_public = public_key(&pc.public)?;
    if pc.v != VERSION || devices::device_id(&pc_public) != pc.id {
        return Err("两端版本不同，请把手机和电脑都更新到最新版本".into());
    }
    let device = pc.id.clone();
    let port = pc.port.unwrap_or(address.port());
    let address = SocketAddrV4::new(*address.ip(), port).to_string();
    let graph_name = pc.graph_name.clone().unwrap_or_default();
    match &record {
        None => {
            let (public, name, a, local, remote, gname) =
                (pc_public, pc.name.clone(), address.clone(), my_graph.clone(), pc.graph.clone(), graph_name.clone());
            blocking(host, move |db| {
                devices::remember(db, devices::Peer {
                    public: &public, name: &name, role: "computer", address: Some(&a),
                    local_graph: Some(&local), remote_graph: Some(&remote), remote_graph_name: Some(&gname),
                })
            })
            .await?;
        }
        Some(r) if pc.id != r.id || pc_public != r.public => return Err(AUTH.into()),
        Some(r) => {
            let bound = (r.local_graph.as_deref(), r.remote_graph.as_deref());
            if !rebind && bound.0.is_some() && bound != (Some(my_graph.as_str()), Some(pc.graph.as_str())) {
                channel.put(b'X', b"graph").await?;
                let message = format!("{GRAPH_MISMATCH}：电脑当前是「{graph_name}」，与上次同步的图谱不同。确认后可手动同步并重新绑定。");
                let (id, m) = (r.id.clone(), message.clone());
                let _ = blocking(host, move |db| devices::record(db, &id, Err(&m), None, None)).await;
                return Err(message);
            }
        }
    }
    let result = phone_session(host, &mut channel, graph, &pc.graph, videos).await;
    let (id, a, graphs) = (device.clone(), address.clone(), (my_graph, pc.graph.clone(), graph_name));
    let outcome = result.as_ref().map(|_| ()).map_err(|e| e.clone());
    let _ = blocking(host, move |db| {
        devices::record(
            db,
            &id,
            outcome.as_ref().map_err(|e| e.as_str()).copied(),
            Some(&a),
            outcome.is_ok().then_some((&graphs.0, &graphs.1, &graphs.2)).map(|(a, b, c)| (a.as_str(), b.as_str(), c.as_str())),
        )
    })
    .await;
    let (notes, assets) = result?;
    Ok(Summary { device, device_name: pc.name, notes, assets })
}

async fn phone_session<H: Host>(
    host: &H,
    channel: &mut Channel,
    graph: i64,
    peer: &str,
    videos: BTreeSet<String>,
) -> Result<(Report, AssetReport)> {
    let mut force = BTreeSet::new();
    let mut rounds = 0;
    let (offer, reply) = loop {
        rounds += 1;
        let (p, f) = (peer.to_string(), force.clone());
        let offer = blocking(host, move |db| sync::offer(db, graph, Some(&p), &f)).await?;
        channel.put(b'O', &offer).await?;
        let (tag, body) = channel.take(LIMIT).await?;
        match tag {
            b'N' if rounds == 1 => {
                force = serde_json::from_slice(&body).map_err(|_| "同步协议错误")?;
            }
            b'R' => break (offer, body),
            _ => return Err("同步协议错误，请确认两端版本一致".into()),
        }
    };
    let f = force.clone();
    let applied = blocking(host, move |db| sync::finish(db, graph, &offer, &reply, &f)).await;
    let report = match applied {
        Ok(report) => report,
        Err(error) => {
            channel.fail(&error).await;
            return Err(error);
        }
    };
    channel.put(b'K', b"").await?;

    let mut assets = AssetReport::default();
    let mine = blocking(host, move |db| files::manifest(db, graph)).await?;
    channel.put_json(b'M', &mine).await?;
    let theirs: AssetOffer = channel.take_json(b'M', LIMIT).await?;
    let list = theirs.assets.clone();
    let plan = blocking(host, move |db| files::plan(db, graph, &list, Some(&videos))).await?;
    assets.linked = plan.linked;
    assets.skipped = plan.skipped;
    assets.deferred = plan.deferred;
    let want = plan.request();
    channel.put_json(b'W', &want).await?;
    let mut meter = Meter::new(pending(&want, &theirs.assets) + pending(&theirs.want, &mine));
    receive_files(channel, host, graph, &plan.want, &mut assets, &mut meter).await?;
    assets.sent = send_files(channel, host, graph, &theirs.want, &mine, &mut meter).await?;
    channel.put(b'D', b"").await?;
    Ok((report, assets))
}

#[tauri::command]
pub async fn lan_pair(app: tauri::AppHandle, graph_id: i64, code: String) -> Result<Summary> {
    parse(&code)?;
    let _busy = Busy::take()?;
    sync_as_phone(&app, graph_id, Target::Code(code), true, BTreeSet::new()).await
}

/// `videos`: paths of the computer's videos the user asked to download to this phone.
#[tauri::command]
pub async fn lan_sync_device(
    app: tauri::AppHandle,
    graph_id: i64,
    device_id: String,
    rebind: bool,
    videos: Option<Vec<String>>,
) -> Result<Summary> {
    let _busy = Busy::take()?;
    let videos = videos.unwrap_or_default().into_iter().take(10_000).collect();
    sync_as_phone(&app, graph_id, Target::Device(device_id), rebind, videos).await
}

// ---- computer side ---------------------------------------------------------------

#[cfg(desktop)]
#[derive(Clone)]
pub(super) struct Ticket {
    key: [u8; 32],
    graph: i64,
    deadline: tokio::time::Instant,
}

#[cfg(desktop)]
/// One incoming session. `authenticated` turns true once the peer proved its key,
/// so failures before that point are not shown to the user.
pub(super) async fn serve_session<H: Host>(
    host: &H,
    mut stream: TcpStream,
    ticket: Option<Ticket>,
    trusted: bool,
    consume: impl FnOnce(),
    authenticated: &mut bool,
    port: u16,
) -> Result<Option<Summary>> {
    let mut mode = [0u8; 1];
    timeout(Duration::from_secs(5), stream.read_exact(&mut mode)).await.map_err(|_| AUTH)?.map_err(|_| AUTH)?;
    let me = blocking(host, devices::identity).await?;
    let mut phone = None;
    let (mut channel, graph) = match (mode[0], ticket) {
        (b'P', Some(t)) if t.deadline > tokio::time::Instant::now() => {
            let channel = timeout(Duration::from_secs(5), Channel::open(stream, Mode::Pair(&t.key), false, |_| true))
                .await
                .map_err(|_| AUTH)??;
            (channel, t.graph)
        }
        (b'T', _) if trusted => {
            let mode = Mode::Trust { local: &me.private, remote: None };
            let channel = timeout(
                Duration::from_secs(5),
                Channel::open(stream, mode, false, |public| {
                    phone = devices::authorize(host.database(), public);
                    phone.is_some()
                }),
            )
            .await
            .map_err(|_| AUTH)??;
            (channel, host.database().current_id()?)
        }
        _ => return Err(AUTH.into()),
    };
    let hello: Hello = channel.take_json(b'H', 64 * 1024).await?;
    let pairing = phone.is_none();
    if pairing {
        // Only a valid authenticated record can consume a code.
        consume();
    }
    *authenticated = true;
    let phone_public = public_key(&hello.public)?;
    if hello.v != VERSION
        || devices::device_id(&phone_public) != hello.id
        || phone.as_ref().is_some_and(|p| p.public != phone_public)
    {
        channel.fail("两端版本不同，请把手机和电脑都更新到最新版本").await;
        return Err("两端版本不同".into());
    }
    let named = blocking(host, move |db| Ok((sync::graph_uid(db, graph)?, super::graphs::graph_name(db, graph)?))).await;
    let (uid, graph_name) = match named {
        Ok(v) => v,
        Err(error) => {
            channel.fail(&error).await;
            return Err(error);
        }
    };
    channel
        .put_json(b'H', &Hello {
            v: VERSION,
            id: me.id.clone(),
            name: me.name.clone(),
            public: hex(&me.public),
            graph: uid.clone(),
            graph_name: Some(graph_name.clone()),
            port: Some(port),
        })
        .await?;
    let device_name = phone.as_ref().map_or(hello.name.clone(), |p| p.name.clone());
    if pairing {
        let (name, remote) = (hello.name.clone(), hello.graph.clone());
        blocking(host, move |db| {
            devices::remember(db, devices::Peer {
                public: &phone_public, name: &name, role: "phone", address: None,
                local_graph: Some(&uid), remote_graph: Some(&remote), remote_graph_name: None,
            })
        })
        .await?;
    }
    let result = computer_session(host, &mut channel, graph).await;
    let id = hello.id.clone();
    let outcome = result.as_ref().map(|_| ()).map_err(|e| e.clone());
    let _ = blocking(host, move |db| devices::record(db, &id, outcome.as_ref().map_err(|e| e.as_str()).copied(), None, None)).await;
    Ok(result?.map(|(notes, assets)| Summary { device: hello.id, device_name, notes, assets }))
}

#[cfg(desktop)]
async fn computer_session<H: Host>(host: &H, channel: &mut Channel, graph: i64) -> Result<Option<(Report, AssetReport)>> {
    let mut report = None;
    for _ in 0..2 {
        let (tag, offer) = channel.take(LIMIT).await?;
        match tag {
            b'X' => return Ok(None),
            b'O' => {}
            _ => return Err("同步协议错误".into()),
        }
        match blocking(host, move |db| sync::exchange(db, graph, &offer)).await {
            Ok(Outcome::Need(need)) => channel.put_json(b'N', &need).await?,
            Ok(Outcome::Reply(reply, r)) => {
                channel.put(b'R', &reply).await?;
                report = Some(r);
                break;
            }
            Err(error) => {
                channel.fail(&error).await;
                return Err(error);
            }
        }
    }
    let report = report.ok_or("同步协议错误")?;
    let (tag, _) = channel.take(4096).await?;
    if tag != b'K' {
        return Err("同步协议错误".into());
    }
    let mut assets = AssetReport::default();
    let phone_list: Vec<Asset> = channel.take_json(b'M', LIMIT).await?;
    let list = phone_list.clone();
    let plan = blocking(host, move |db| files::plan(db, graph, &list, None)).await?;
    assets.linked = plan.linked;
    assets.skipped = plan.skipped;
    let mine = blocking(host, move |db| files::manifest(db, graph)).await?;
    let want = plan.request();
    channel.put_json(b'M', &AssetOffer { assets: mine.clone(), want: want.clone() }).await?;
    let phone_wants: Vec<Want> = channel.take_json(b'W', LIMIT).await?;
    let mut meter = Meter::new(pending(&phone_wants, &mine) + pending(&want, &phone_list));
    assets.sent = send_files(channel, host, graph, &phone_wants, &mine, &mut meter).await?;
    receive_files(channel, host, graph, &plan.want, &mut assets, &mut meter).await?;
    let (tag, _) = channel.take(4096).await?;
    if tag != b'D' {
        return Err("同步协议错误".into());
    }
    Ok(Some((report, assets)))
}

#[cfg(desktop)]
pub use server::*;

#[cfg(desktop)]
mod server {
    use super::*;
    use std::{
        net::UdpSocket as StdUdp,
        sync::{Arc, Mutex},
        time::{SystemTime, UNIX_EPOCH},
    };
    use tauri::Emitter;
    use tokio::{net::TcpListener, sync::oneshot};

    const TTL: Duration = Duration::from_secs(300);
    const DEFAULT_PORT: u16 = 45_872;

    struct Running {
        port: u16,
        _stop: oneshot::Sender<()>,
    }

    #[derive(Default)]
    pub struct Lan {
        ticket: Arc<Mutex<Option<Ticket>>>,
        running: Mutex<Option<Running>>,
    }

    #[derive(Serialize)]
    pub struct Pairing {
        code: String,
        address: String,
        expires: u64,
    }

    #[derive(Serialize)]
    pub struct LanState {
        listening: Option<u16>,
        address: Option<String>,
    }

    fn lan_ip() -> Option<Ipv4Addr> {
        // UDP connect selects an outbound interface without sending packets.
        let route = StdUdp::bind("0.0.0.0:0").ok()?;
        ["192.0.2.1:9", "192.168.1.1:9", "192.168.0.1:9", "10.0.0.1:9"].into_iter().find_map(|target| {
            route.connect(target).ok()?;
            match route.local_addr().ok()?.ip() {
                std::net::IpAddr::V4(ip) if local(ip) && !ip.is_loopback() => Some(ip),
                _ => None,
            }
        })
    }

    /// Start or stop listening: while pairing, or for trusted phones when allowed.
    pub fn refresh(app: &tauri::AppHandle) {
        if let Err(error) = ensure(app) {
            eprintln!("局域网同步监听失败 {error}");
        }
    }

    fn ensure(app: &tauri::AppHandle) -> Result<Option<u16>> {
        let lan = app.state::<Lan>();
        let database = app.state::<Database>();
        let pairing = lan
            .ticket
            .lock()
            .map_err(|_| "局域网服务不可用")?
            .as_ref()
            .is_some_and(|t| t.deadline > tokio::time::Instant::now());
        let (listen, saved) = devices::listen_settings(&database)?;
        let phones = devices::trusted(&database)?.iter().any(|d| d.role == "phone");
        let want = pairing || (listen && phones);
        let mut running = lan.running.lock().map_err(|_| "局域网服务不可用")?;
        if !want {
            running.take();
            return Ok(None);
        }
        if let Some(r) = running.as_ref() {
            return Ok(Some(r.port));
        }
        let listener = std::net::TcpListener::bind((Ipv4Addr::UNSPECIFIED, saved.unwrap_or(DEFAULT_PORT)))
            .or_else(|_| std::net::TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0)))
            .map_err(network)?;
        listener.set_nonblocking(true).map_err(network)?;
        let port = listener.local_addr().map_err(network)?.port();
        if saved != Some(port) {
            devices::save_port(&database, port)?;
        }
        let udp = StdUdp::bind((Ipv4Addr::UNSPECIFIED, port)).ok().and_then(|s| s.set_nonblocking(true).ok().map(|()| s));
        let (stop, stopped) = oneshot::channel();
        *running = Some(Running { port, _stop: stop });
        let app = app.clone();
        let ticket = lan.ticket.clone();
        tauri::async_runtime::spawn(async move {
            if let Err(error) = run(app, listener, udp, port, ticket, stopped).await {
                eprintln!("局域网同步监听结束 {error}");
            }
        });
        Ok(Some(port))
    }

    async fn run(
        app: tauri::AppHandle,
        listener: std::net::TcpListener,
        udp: Option<StdUdp>,
        port: u16,
        ticket: Arc<Mutex<Option<Ticket>>>,
        mut stopped: oneshot::Receiver<()>,
    ) -> Result<()> {
        let listener = TcpListener::from_std(listener).map_err(network)?;
        let udp = udp.and_then(|s| UdpSocket::from_std(s).ok());
        let mut buf = [0u8; 64];
        loop {
            let probe = async {
                match &udp {
                    Some(socket) => socket.recv_from(&mut buf).await.ok(),
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                biased;
                _ = &mut stopped => return Ok(()),
                Some((n, from)) = probe => {
                    let me = blocking(&app, devices::identity).await?;
                    if let (Some(socket), std::net::SocketAddr::V4(from)) = (&udp, from)
                        && local(*from.ip()) && n == 5 + 32 && buf[..5] == *b"LSF?2" && buf[5..37] == *me.id.as_bytes()
                    {
                        let reply = [b"LSF!2".as_slice(), me.id.as_bytes(), &port.to_be_bytes()].concat();
                        let _ = socket.send_to(&reply, from).await;
                    }
                }
                accepted = listener.accept() => {
                    let Ok((stream, addr)) = accepted else { continue };
                    if !matches!(addr.ip(), std::net::IpAddr::V4(ip) if local(ip)) {
                        continue;
                    }
                    let current = ticket.lock().ok().and_then(|t| t.clone());
                    let trusted = devices::listen_settings(app.state::<Database>().inner()).map(|s| s.0).unwrap_or(false);
                    let used = ticket.clone();
                    let mut authenticated = false;
                    let session = serve_session(&app, stream, current, trusted, move || {
                        if let Ok(mut t) = used.lock() { t.take(); }
                    }, &mut authenticated, port);
                    let result = tokio::select! {
                        biased;
                        _ = &mut stopped => return Ok(()),
                        // Large videos can take a while; a stalled peer still times out per record.
                        r = timeout(Duration::from_secs(6 * 3600), session) => r.unwrap_or_else(|_| Err(TIMEOUT.into())),
                    };
                    match result {
                        Ok(Some(summary)) => { let _ = app.emit("lan-synced", summary); }
                        Ok(None) => {}
                        Err(error) if authenticated => { let _ = app.emit("lan-error", error); }
                        Err(_) => {}
                    }
                    refresh(&app);
                }
            }
        }
    }

    #[tauri::command]
    pub fn lan_stop(app: tauri::AppHandle, lan: tauri::State<Lan>) -> Result<()> {
        lan.ticket.lock().map_err(|_| "无法停止配对")?.take();
        refresh(&app);
        Ok(())
    }

    #[tauri::command]
    pub fn lan_state(app: tauri::AppHandle, lan: tauri::State<Lan>) -> Result<LanState> {
        let listening = lan.running.lock().map_err(|_| "局域网服务不可用")?.as_ref().map(|r| r.port);
        let _ = app;
        Ok(LanState { listening, address: lan_ip().map(|ip| ip.to_string()) })
    }

    #[tauri::command]
    pub fn lan_start(app: tauri::AppHandle, lan: tauri::State<Lan>, graph_id: i64) -> Result<Pairing> {
        if app.state::<Database>().current_id()? != graph_id {
            return Err("当前图谱已切换".into());
        }
        let ip = lan_ip().ok_or("找不到局域网 IPv4 地址，请连接 Wi-Fi 并检查 VPN")?;
        let mut key = [0; 32];
        getrandom::fill(&mut key).map_err(|_| "无法生成配对密钥")?;
        let deadline = tokio::time::Instant::now() + TTL;
        *lan.ticket.lock().map_err(|_| "无法开启配对")? = Some(Ticket { key, graph: graph_id, deadline });
        let port = match ensure(&app) {
            Ok(Some(port)) => port,
            other => {
                lan.ticket.lock().map_err(|_| "无法开启配对")?.take();
                return Err(other.err().unwrap_or_else(|| "无法开启监听".into()));
            }
        };
        let address = format!("{ip}:{port}");
        let code = format!("lsf2:{address}:{}", URL_SAFE_NO_PAD.encode(key));
        let expires = (SystemTime::now().duration_since(UNIX_EPOCH).map_err(|_| "系统时间异常")? + TTL).as_millis() as u64;
        let ticket = lan.ticket.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(TTL).await;
            let expired = ticket.lock().is_ok_and(|mut t| {
                let same = t.as_ref().is_some_and(|t| t.key == key);
                if same {
                    t.take();
                }
                same
            });
            if expired {
                let _ = app.emit("lan-error", "配对已过期，请重新生成配对串");
            }
            refresh(&app);
        });
        Ok(Pairing { code, address, expires })
    }
}

#[cfg(all(test, desktop))]
mod tests {
    use super::*;
    use std::{fs, sync::Arc};
    use tokio::{net::TcpListener, time::Instant};

    #[test]
    fn only_local_addresses_and_full_keys() {
        let key = URL_SAFE_NO_PAD.encode([1; 32]);
        for addr in ["example.com:80", "1.1.1.1:80", "10.1.2.3:0"] {
            assert!(parse(&format!("lsf2:{addr}:{key}")).is_err());
        }
        assert!(parse("lsf2:192.168.1.1:80:secret").is_err());
        assert!(parse(&format!("lsf1:192.168.1.1:80:{key}")).is_err());
        assert!(parse(&format!("lsf2:192.168.1.1:80:{key}")).is_ok());
    }

    async fn pipe(key: [u8; 32]) -> (Channel, Channel) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let stream = TcpStream::connect(listener.local_addr().unwrap()).await.unwrap();
        let mut peer = listener.accept().await.unwrap().0;
        let server = async {
            let mut mode = [0];
            peer.read_exact(&mut mode).await.unwrap();
            assert_eq!(mode[0], b'P');
            Channel::open(peer, Mode::Pair(&key), false, |_| true).await
        };
        let (client, server) = tokio::join!(Channel::open(stream, Mode::Pair(&key), true, |_| true), server);
        (client.unwrap(), server.unwrap())
    }

    #[tokio::test]
    async fn oversized_header_and_replayed_records_are_rejected() {
        let (mut client, mut server) = pipe([2; 32]).await;
        let mut header = [0; 4 + TAG];
        client.noise.write_message(&u32::MAX.to_be_bytes(), &mut header).unwrap();
        client.stream.write_all(&header).await.unwrap();
        assert_eq!(server.receive(LIMIT).await.unwrap_err(), SIZE);

        let mut captured = [0; 4 + TAG];
        for first in [true, false] {
            let (mut client, mut server) = pipe([3; 32]).await;
            if first {
                client.noise.write_message(&0u32.to_be_bytes(), &mut captured).unwrap();
                client.stream.write_all(&captured).await.unwrap();
                assert!(server.receive(LIMIT).await.unwrap().is_empty());
            }
            client.stream.write_all(&captured).await.unwrap();
            assert_eq!(server.receive(LIMIT).await.unwrap_err(), AUTH);
        }
    }

    struct Pair {
        root: std::path::PathBuf,
        pc: Arc<Database>,
        phone: Arc<Database>,
    }
    impl Drop for Pair {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }
    fn setup() -> Pair {
        let root = std::env::temp_dir().join(format!("lf-lan-{}", super::devices::tests::getrandom_u64()));
        let make = |name: &str| {
            let dir = root.join(name);
            fs::create_dir_all(&dir).unwrap();
            Arc::new(Database::new(dir).unwrap())
        };
        let pair = Pair { pc: make("pc"), phone: make("phone"), root: root.clone() };
        pair.pc.open().unwrap().batch(&format!(
            "INSERT INTO pages(title,title_lower) VALUES('电脑','电脑');
             INSERT INTO blocks(page_id,position,content) VALUES(last_insert_rowid(),0,'{}');",
            "同步".repeat(RECORD / 3)
        )).unwrap();
        pair
    }
    fn image(db: &Database, page: &str, bytes: &[u8]) -> String {
        let path = crate::assets::save_image(&db.open().unwrap(), db.asset_root(), bytes).unwrap();
        let conn = db.open().unwrap();
        let page = super::super::find_or_create_page(&conn, page).unwrap().id;
        let block = super::super::insert_block(&conn, page, None, None).unwrap();
        super::super::save_block(&conn, block.id, &format!("图 ![]({path})"), false, None).unwrap();
        path
    }
    fn contents(db: &Database) -> Vec<String> {
        db.open().unwrap().query("SELECT content FROM blocks ORDER BY content", &[], |r| r.text(0).unwrap()).unwrap()
    }

    /// A small MP4 recorded on this device, referenced from a video block.
    fn video(db: &Database, page: &str, tag: &[u8]) -> String {
        let bytes: Vec<u8> = b"\0\0\0\x18ftypmp42\0\0\0\0mp42isom".iter().chain(tag).copied().collect();
        let source = db.asset_root().join(format!("recording-{}.bin", tag.len()));
        fs::write(&source, bytes).unwrap();
        let path = crate::assets::video::adopt_video(db, &source).unwrap();
        assert!(path.ends_with(".mp4") && !source.exists());
        let conn = db.open().unwrap();
        let page = super::super::find_or_create_page(&conn, page).unwrap().id;
        let block = super::super::insert_block(&conn, page, None, None).unwrap();
        super::super::save_block(&conn, block.id, &format!("{{{{video {path}}}}}{{width=560 align=center}}"), false, None).unwrap();
        path
    }

    /// Bind a new port and point the phone's saved computer address at it.
    async fn moved(phone: &Database) -> TcpListener {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        for d in super::devices::trusted(phone).unwrap() {
            super::devices::record(phone, &d.id, Ok(()), Some(&addr), None).unwrap();
        }
        listener
    }

    /// Serve exactly one connection with the given ticket.
    async fn serve_once(pc: Arc<Database>, listener: TcpListener, ticket: Option<Ticket>) -> Result<Option<Summary>> {
        let (stream, _) = listener.accept().await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let mut authenticated = false;
        serve_session(&pc, stream, ticket, true, || {}, &mut authenticated, port).await
    }

    #[tokio::test]
    async fn pairing_then_trusted_reconnect_with_images_and_revocation() {
        let t = setup();
        let pc_image = image(&t.pc, "电脑图片", b"\x89PNG\r\n\x1a\nfrom-the-computer");
        let phone_image = image(&t.phone, "手机图片", b"\xff\xd8\xff\xe0from-the-phone-camera");
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let key = [7; 32];
        let ticket = Ticket { key, graph: 1, deadline: Instant::now() + Duration::from_secs(30) };
        let wrong = format!("lsf2:{addr}:{}", URL_SAFE_NO_PAD.encode([8; 32]));

        // A wrong code is rejected before any note data is exchanged.
        let (server, client) = tokio::join!(
            serve_once(t.pc.clone(), listener, Some(ticket.clone())),
            sync_as_phone(&t.phone, 1, Target::Code(wrong), true, BTreeSet::new())
        );
        assert!(server.is_err() && client.is_err());

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let right = format!("lsf2:{}:{}", listener.local_addr().unwrap(), URL_SAFE_NO_PAD.encode(key));
        let (server, client) = tokio::join!(
            serve_once(t.pc.clone(), listener, Some(ticket.clone())),
            sync_as_phone(&t.phone, 1, Target::Code(right.clone()), true, BTreeSet::new())
        );
        let summary = client.unwrap();
        server.unwrap().unwrap();
        assert_eq!((summary.assets.received, summary.assets.sent), (1, 1));
        for (db, path) in [(&t.pc, &phone_image), (&t.phone, &pc_image)] {
            assert!(db.asset_root().join(path).is_file());
        }
        assert_eq!(contents(&t.pc), contents(&t.phone));

        // Reconnect without a code using the stored keys. Nothing is re-sent.
        let computer = super::devices::trusted(&t.phone).unwrap().pop().unwrap();
        assert_eq!(computer.role, "computer");
        t.phone.open().unwrap().batch("UPDATE blocks SET content='手机改了' WHERE content LIKE '图%' AND page_id=(SELECT id FROM pages WHERE title='手机图片')").unwrap();
        let listener = moved(&t.phone).await;
        let (server, client) = tokio::join!(
            serve_once(t.pc.clone(), listener, None),
            sync_as_phone(&t.phone, 1, Target::Device(computer.id.clone()), false, BTreeSet::new())
        );
        let summary = client.unwrap();
        server.unwrap().unwrap();
        assert_eq!((summary.notes.sent, summary.assets.received, summary.assets.sent), (1, 0, 0));
        assert!(contents(&t.pc).contains(&"手机改了".to_string()));

        // A computer that switched graphs is not merged silently.
        let other = super::super::graphs::create_initialized(&t.pc, "另一个", None, |_| Ok(())).unwrap();
        super::super::graphs::switch_graph(&t.pc, other).unwrap();
        let listener = moved(&t.phone).await;
        let (server, client) = tokio::join!(
            serve_once(t.pc.clone(), listener, None),
            sync_as_phone(&t.phone, 1, Target::Device(computer.id.clone()), false, BTreeSet::new())
        );
        assert!(client.unwrap_err().starts_with(GRAPH_MISMATCH));
        assert!(server.unwrap().is_none());
        super::super::graphs::switch_graph(&t.pc, 1).unwrap();

        // Revoked on the computer: the handshake fails and the phone is told why.
        let phone_id = super::devices::trusted(&t.pc).unwrap().pop().unwrap().id;
        t.pc.registry().unwrap().execute("DELETE FROM trusted_devices WHERE id=?1", &[crate::sqlite::Value::Text(&phone_id)]).unwrap();
        let listener = moved(&t.phone).await;
        let (server, client) = tokio::join!(
            serve_once(t.pc.clone(), listener, None),
            sync_as_phone(&t.phone, 1, Target::Device(computer.id.clone()), false, BTreeSet::new())
        );
        assert!(server.is_err());
        assert_eq!(client.unwrap_err(), REVOKED);
        // The used code does not work a second time.
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let used = format!("lsf2:{}:{}", listener.local_addr().unwrap(), URL_SAFE_NO_PAD.encode(key));
        let (server, client) = tokio::join!(
            serve_once(t.pc.clone(), listener, None),
            sync_as_phone(&t.phone, 1, Target::Code(used), true, BTreeSet::new())
        );
        assert!(server.is_err() && client.is_err());
    }

    #[tokio::test]
    async fn interrupted_attachment_transfer_resumes_and_keeps_local_files() {
        let t = setup();
        let big: Vec<u8> = b"\x89PNG\r\n\x1a\n".iter().copied().chain((0..3 * files::CHUNK).map(|i| (i % 251) as u8)).collect();
        let path = image(&t.pc, "大图", &big);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let key = [5; 32];
        let ticket = Ticket { key, graph: 1, deadline: Instant::now() + Duration::from_secs(30) };
        // A relay cuts the link after 1.5 MiB from the computer: notes are done, the image is not.
        let relay = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let relay_addr = relay.local_addr().unwrap();
        let code = format!("lsf2:{relay_addr}:{}", URL_SAFE_NO_PAD.encode(key));
        let cut = async {
            let (mut phone_side, _) = relay.accept().await.unwrap();
            let mut pc_side = TcpStream::connect(addr).await.unwrap();
            let (mut pr, mut pw) = phone_side.split();
            let (mut cr, mut cw) = pc_side.split();
            let up = tokio::io::copy(&mut pr, &mut cw);
            let down = async {
                let mut left = 1_500_000usize;
                let mut buf = vec![0; 16 * 1024];
                while left > 0 {
                    let n = cr.read(&mut buf).await.unwrap_or(0);
                    if n == 0 { break }
                    let n = n.min(left);
                    pw.write_all(&buf[..n]).await.unwrap();
                    left -= n;
                }
            };
            tokio::select! { _ = up => {}, _ = down => {} }
        };
        let server = async {
            let (stream, _) = listener.accept().await.unwrap();
            let mut authenticated = false;
            serve_session(&t.pc, stream, Some(ticket.clone()), true, || {}, &mut authenticated, addr.port()).await
        };
        let (_, server, client) = tokio::join!(cut, server, sync_as_phone(&t.phone, 1, Target::Code(code), true, BTreeSet::new()));
        assert!(server.is_err());
        assert!(client.is_err());
        assert!(!t.phone.asset_root().join(&path).exists());
        // The bytes that arrived are kept, and the next sync asks only for the rest.
        let offered = files::manifest(&t.pc, 1).unwrap();
        let plan = files::plan(&t.phone, 1, &offered, None).unwrap();
        let held = plan.want[0].1;
        assert!(held > 0 && held < big.len() as u64, "partial file kept: {held}");
        // Notes were committed before attachments, so the retry is an ordinary trusted sync.
        let computer = super::devices::trusted(&t.phone).unwrap().pop().unwrap();
        let listener = moved(&t.phone).await;
        let (server, client) = tokio::join!(
            serve_once(t.pc.clone(), listener, None),
            sync_as_phone(&t.phone, 1, Target::Device(computer.id), false, BTreeSet::new())
        );
        server.unwrap();
        assert_eq!(client.unwrap().assets.received, 1);
        assert_eq!(fs::read(t.phone.asset_root().join(&path)).unwrap(), big);
        let leftovers = fs::read_dir(t.phone.asset_root().join("assets")).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().ends_with(".part")).count();
        assert_eq!(leftovers, 0);
    }

    #[tokio::test]
    async fn phone_videos_upload_and_computer_videos_download_on_request() {
        let t = setup();
        let recorded = video(&t.phone, "手机录像", b"from the phone camera");
        let course = video(&t.pc, "电脑课程", b"a long course video on the computer");
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let key = [9; 32];
        let ticket = Ticket { key, graph: 1, deadline: Instant::now() + Duration::from_secs(30) };
        let code = format!("lsf2:{addr}:{}", URL_SAFE_NO_PAD.encode(key));
        let (server, client) = tokio::join!(
            serve_once(t.pc.clone(), listener, Some(ticket)),
            sync_as_phone(&t.phone, 1, Target::Code(code), true, BTreeSet::new())
        );
        // The phone's recording reaches the computer; the computer's video waits.
        assert_eq!(server.unwrap().unwrap().assets.received, 1);
        let first = client.unwrap();
        assert_eq!((first.assets.sent, first.assets.received, first.assets.deferred), (1, 0, 1));
        assert!(t.pc.asset_root().join(&recorded).exists());
        assert!(!t.phone.asset_root().join(&course).exists());
        // Asked for by path, it downloads on the next sync and is registered.
        let computer = super::devices::trusted(&t.phone).unwrap().pop().unwrap();
        let listener = moved(&t.phone).await;
        let (server, client) = tokio::join!(
            serve_once(t.pc.clone(), listener, None),
            sync_as_phone(&t.phone, 1, Target::Device(computer.id), false, BTreeSet::from([course.clone()]))
        );
        server.unwrap();
        let second = client.unwrap();
        assert_eq!((second.assets.received, second.assets.deferred), (1, 0));
        assert_eq!(fs::read(t.phone.asset_root().join(&course)).unwrap(), fs::read(t.pc.asset_root().join(&course)).unwrap());
        assert!(files::manifest(&t.phone, 1).unwrap().iter().any(|a| a.path == course));
    }

    /// Rebinds the fixed emulator port between rounds even while the previous
    /// connection is still in TIME_WAIT.
    fn rebind(port: u16) -> TcpListener {
        let socket = tokio::net::TcpSocket::new_v4().unwrap();
        socket.set_reuseaddr(true).unwrap();
        socket.bind(([127, 0, 0, 1], port).into()).unwrap();
        socket.listen(8).unwrap()
    }

    #[tokio::test]
    #[ignore = "requires a prepared Android emulator and LF_EMULATOR_SYNC=1"]
    async fn emulator_sync() {
        use std::{io::Write, path::PathBuf};
        assert!(std::env::var("LF_EMULATOR_SYNC").as_deref() == Ok("1"));
        struct Cleanup {
            root: PathBuf,
            code: Option<PathBuf>,
        }
        impl Drop for Cleanup {
            fn drop(&mut self) {
                if let Some(path) = &self.code {
                    let _ = fs::remove_file(path);
                }
                let _ = fs::remove_dir_all(&self.root);
            }
        }
        let root = std::env::temp_dir().join(format!("lf-emulator-{}", getrandom::u64().unwrap()));
        fs::create_dir(&root).unwrap();
        let mut cleanup = Cleanup { root: root.clone(), code: None };
        let desktop = Arc::new(Database::new(root).unwrap());
        // A real 96x64 teal PNG so the phone preview can be checked by eye.
        const PNG: &[u8] = b"\x89\x50\x4e\x47\x0d\x0a\x1a\x0a\x00\x00\x00\x0d\x49\x48\x44\x52\x00\x00\x00\x60\x00\x00\x00\x40\x08\x02\x00\x00\x00\x6a\x56\xe5\x59\x00\x00\x00\x67\x49\x44\x41\x54\x78\xda\xed\xd0\x31\x0d\x00\x00\x08\x03\xb0\xa9\x45\x02\xfa\xe7\x80\x9b\xa3\x49\x15\x34\xd9\xe1\xa2\x40\x90\x20\x41\x82\x04\x09\x12\x24\x08\x41\x82\x04\x09\x12\x24\x48\x90\x20\x04\x09\x12\x24\x48\x90\x20\x41\x82\x10\x24\x48\x90\x20\x41\x82\x04\x09\x12\x84\x20\x41\x82\x04\x09\x12\x24\x48\x10\x82\x04\x09\x12\x24\x48\x90\x20\x41\x08\x12\x24\x48\x90\x20\x41\x82\x04\x09\x42\x90\x20\x41\x82\xfe\x29\x62\x6a\xa1\x2d\x93\x0f\xb6\xbf\x00\x00\x00\x00\x49\x45\x4e\x44\xae\x42\x60\x82";
        // Bytes after IEND make each run's image new to a phone that kept earlier test assets.
        let mut png = PNG.to_vec();
        png.extend_from_slice(&getrandom::u64().unwrap().to_le_bytes());
        image(&desktop, "电脑端同步验证", &png);
        // Optional real MP4 for the on-demand download round. A trailing `free` box
        // keeps it playable while giving it a hash the phone does not have yet.
        let desktop_video = std::env::var("LF_EMULATOR_DESKTOP_VIDEO").ok().map(|source| {
            let mut bytes = fs::read(source).unwrap();
            bytes.extend_from_slice(b"\0\0\0\x10freedesktop-copy");
            let staged = desktop.asset_root().join("desktop-video.bin");
            fs::write(&staged, bytes).unwrap();
            let path = crate::assets::video::adopt_video(&desktop, &staged).unwrap();
            let conn = desktop.open().unwrap();
            let page = super::super::find_or_create_page(&conn, "电脑端视频验证").unwrap().id;
            let block = super::super::insert_block(&conn, page, None, None).unwrap();
            super::super::save_block(&conn, block.id, &format!("{{{{video {path}}}}}{{width=560 align=center}}"), false, None).unwrap();
            path
        });
        // Optional learning-progress round: a course with one finished lesson; the phone finishes
        // the second one and adds a timestamped note before the trusted round.
        let study = std::env::var("LF_EMULATOR_STUDY").as_deref() == Ok("1");
        if study {
            let conn = desktop.open().unwrap();
            for (n, video) in [(1, "BV1GJ411x7h7?p=1"), (2, "BV1GJ411x7h7?p=2")] {
                let page = super::super::find_or_create_page(&conn, &format!("模拟器课程 · 第{n}课")).unwrap().id;
                let block = super::super::insert_block(&conn, page, None, None).unwrap();
                super::super::save_block(&conn, block.id, &format!("{{{{video bilibili:{video}}}}}"), false, None).unwrap();
            }
            conn.batch("INSERT INTO courses(name) VALUES('模拟器课程');
                INSERT INTO course_lessons(course_id,video_id,block_id,title,position)
                  SELECT 1,v.video_id,v.block_id,'第'||r.part||'课',r.part FROM block_videos v JOIN video_resources r ON r.id=v.video_id;
                INSERT INTO video_study(video_id,completed_day) SELECT id,'2026-12-19' FROM video_resources WHERE part=1;
                UPDATE study_settings SET daily_goal=2;").unwrap();
        }
        let listener = rebind(19086);
        let mut key = [0; 32];
        getrandom::fill(&mut key).unwrap();
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().unwrap().join(".agent");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("emulator-code.tmp");
        let mut file = fs::File::create_new(&path).unwrap();
        cleanup.code = Some(path);
        write!(file, "lsf2:10.0.2.2:19086:{}", URL_SAFE_NO_PAD.encode(key)).unwrap();
        drop(file);
        let ticket = Ticket { key, graph: 1, deadline: Instant::now() + Duration::from_secs(90) };
        let summary = timeout(Duration::from_secs(90), serve_once(desktop.clone(), listener, Some(ticket)))
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        eprintln!("emulator sync: {summary:?}");
        let matches = desktop
            .open()
            .unwrap()
            .query("SELECT 1 FROM blocks WHERE instr(content,'移动端重启验证') > 0", &[], |_| ())
            .unwrap();
        assert!(!matches.is_empty(), "未收到移动端重启验证测试块");
        assert_eq!(summary.assets.sent, 1, "电脑图片未传到模拟器，或电脑视频未经请求就被下载");
        if std::env::var("LF_EMULATOR_PHONE_IMAGE").as_deref() == Ok("1") {
            assert!(summary.assets.received >= 1, "未收到手机图片");
        }
        if std::env::var("LF_EMULATOR_PHONE_VIDEO").as_deref() == Ok("1") {
            let videos = desktop.open().unwrap().query("SELECT rel_path FROM assets WHERE mime='video/mp4'", &[], |r| r.text(0).unwrap()).unwrap();
            let received: Vec<_> = videos.iter().filter(|p| Some(*p) != desktop_video.as_ref()).collect();
            assert!(!received.is_empty(), "未收到手机录像");
            eprintln!("phone video on desktop: {received:?}");
        }
        // Second round without a code: the phone reconnects with its stored key.
        desktop.open().unwrap().batch(
            "INSERT INTO blocks(page_id,position,content) SELECT id,1,'trusted round from desktop' FROM pages WHERE title='电脑端同步验证'",
        ).unwrap();
        eprintln!("waiting for a trusted sync from the emulator");
        let listener = rebind(19086);
        let summary = timeout(Duration::from_secs(180), serve_once(desktop.clone(), listener, None))
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        eprintln!("trusted sync: {summary:?}");
        // With a desktop video, this round is the one the phone's 下载到本机 tap starts.
        let expected = usize::from(desktop_video.is_some());
        assert!(summary.notes.sent >= 1 && summary.assets.sent == expected, "增量回连结果不符：{summary:?}");
        if study {
            let conn = desktop.open().unwrap();
            let done = conn.query("SELECT r.part,s.completed_day FROM video_resources r JOIN video_study s ON s.video_id=r.id ORDER BY r.part", &[], |r| (r.int(0), r.text(1))).unwrap();
            eprintln!("study marks on desktop: {done:?}");
            assert!(done.len() == 2 && done.iter().all(|(_, day)| day.is_some()), "未收到手机上的学完标记");
            let notes = conn.query("SELECT b.content FROM video_anchors a JOIN blocks b ON b.id=a.block_id", &[], |r| r.text(0).unwrap()).unwrap();
            eprintln!("lesson notes on desktop: {notes:?}");
            assert!(!notes.is_empty(), "未收到手机上的时间点笔记");
        }
        // Third round after revocation: the handshake is refused.
        let id = super::devices::trusted(&desktop).unwrap().pop().unwrap().id;
        desktop.registry().unwrap().execute("DELETE FROM trusted_devices WHERE id=?1", &[crate::sqlite::Value::Text(&id)]).unwrap();
        eprintln!("waiting for a refused sync from the emulator");
        let listener = rebind(19086);
        let refused = timeout(Duration::from_secs(180), serve_once(desktop.clone(), listener, None)).await.unwrap();
        assert!(refused.is_err());
    }
}
