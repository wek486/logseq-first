use super::{
    Database, Result,
    sync::{self, Report},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use std::{net::SocketAddrV4, time::Duration};
use tauri::Manager;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    time::timeout,
};

const LIMIT: usize = 64 * 1024 * 1024;
const CHUNK: usize = 60 * 1024;
const TAG: usize = 16;
const AUTH: &str = "无法验证配对，请检查配对串或重新配对";
const SIZE: &str = "单次同步数据超过 64 MiB";
const TIMEOUT: &str = "同步超时，请检查局域网连接并重新配对";
const TRANSFER: Duration = Duration::from_secs(120);

fn network(e: std::io::Error) -> String {
    format!("局域网连接失败，请检查配对串、Wi-Fi 和防火墙（{e}）")
}

fn parse(code: &str) -> Result<(SocketAddrV4, [u8; 32])> {
    let invalid = "配对串无效，请完整复制电脑上的配对串";
    let (addr, key) = code
        .trim()
        .strip_prefix("lsf1:")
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

fn local(ip: std::net::Ipv4Addr) -> bool {
    ip.is_private() || ip.is_link_local() || ip.is_loopback()
}

struct Channel {
    stream: TcpStream,
    noise: snow::TransportState,
}

impl Channel {
    // NNpsk0 uses two fixed 48-byte messages (ephemeral key + tag, empty payload).
    // No application data until both fresh ephemeral keys enter the transcript.
    async fn open(mut stream: TcpStream, key: &[u8; 32], client: bool) -> Result<Self> {
        let params = "Noise_NNpsk0_25519_ChaChaPoly_BLAKE2s"
            .parse()
            .map_err(|_| AUTH)?;
        let builder = snow::Builder::new(params)
            .prologue(b"logseq-first/lan/1")
            .map_err(|_| AUTH)?
            .psk(0, key)
            .map_err(|_| AUTH)?;
        let mut hs = if client {
            builder.build_initiator()
        } else {
            builder.build_responder()
        }
        .map_err(|_| AUTH)?;
        let mut frame = [0; 48];
        for sending in [client, !client] {
            if sending {
                let n = hs.write_message(&[], &mut frame).map_err(|_| AUTH)?;
                stream.write_all(&frame[..n]).await.map_err(network)?;
            } else {
                stream.read_exact(&mut frame).await.map_err(|_| AUTH)?;
                hs.read_message(&frame, &mut []).map_err(|_| AUTH)?;
            }
        }
        Ok(Self {
            stream,
            noise: hs.into_transport_mode().map_err(|_| AUTH)?,
        })
    }

    // Encrypt the total length before allocating on receive. All remaining
    // record sizes are implicit. Noise authenticates order and direction.
    async fn send(&mut self, data: &[u8]) -> Result<()> {
        if data.len() > LIMIT {
            return Err(SIZE.into());
        }
        let len = (data.len() as u32).to_be_bytes();
        let mut buf = vec![0; CHUNK + TAG];
        for chunk in std::iter::once(len.as_slice()).chain(data.chunks(CHUNK)) {
            let n = self
                .noise
                .write_message(chunk, &mut buf)
                .map_err(|_| AUTH)?;
            self.stream.write_all(&buf[..n]).await.map_err(network)?;
        }
        Ok(())
    }

    async fn receive(&mut self, limit: usize) -> Result<Vec<u8>> {
        let mut header = [0; 4 + TAG];
        self.stream.read_exact(&mut header).await.map_err(network)?;
        let mut len = [0; 4];
        self.noise
            .read_message(&header, &mut len)
            .map_err(|_| AUTH)?;
        let len = u32::from_be_bytes(len) as usize;
        if len > limit {
            return Err(SIZE.into());
        }
        let mut data = vec![0; len];
        let mut buf = vec![0; CHUNK + TAG];
        for chunk in data.chunks_mut(CHUNK) {
            let frame = &mut buf[..chunk.len() + TAG];
            self.stream.read_exact(frame).await.map_err(network)?;
            self.noise.read_message(frame, chunk).map_err(|_| AUTH)?;
        }
        Ok(data)
    }
}

async fn dial(code: &str, offer: &[u8]) -> Result<(Channel, Vec<u8>)> {
    let (addr, key) = parse(code)?;
    let mut channel = timeout(Duration::from_secs(10), async {
        let stream = TcpStream::connect(addr).await.map_err(network)?;
        Channel::open(stream, &key, true).await
    })
    .await
    .map_err(|_| TIMEOUT)??;
    let reply = timeout(TRANSFER, async {
        channel.send(offer).await?;
        channel.receive(LIMIT).await
    })
    .await
    .map_err(|_| TIMEOUT)??;
    if reply.is_empty() {
        return Err("电脑处理同步失败，请查看电脑上的提示".into());
    }
    Ok((channel, reply))
}

#[tauri::command]
pub async fn lan_sync(app: tauri::AppHandle, graph_id: i64, code: String) -> Result<Report> {
    parse(&code)?;
    let handle = app.clone();
    let offer = tauri::async_runtime::spawn_blocking(move || {
        sync::offer(&handle.state::<Database>(), graph_id)
    })
    .await
    .map_err(|e| e.to_string())??;
    let (mut channel, reply) = dial(&code, &offer).await?;
    let report = tauri::async_runtime::spawn_blocking(move || {
        sync::finish(&app.state::<Database>(), graph_id, &offer, &reply)
    })
    .await
    .map_err(|e| e.to_string())??;
    timeout(Duration::from_secs(5), channel.send(b"ok"))
        .await
        .map_err(|_| TIMEOUT)??;
    Ok(report)
}

#[cfg(desktop)]
pub use server::*;

#[cfg(desktop)]
mod server {
    use super::*;
    use std::{
        net::{Ipv4Addr, UdpSocket},
        sync::Mutex,
        time::{SystemTime, UNIX_EPOCH},
    };
    use tauri::{Emitter, State};
    use tokio::{net::TcpListener, sync::oneshot, time::Instant};

    const TTL: Duration = Duration::from_secs(300);

    #[derive(Default)]
    pub struct Lan(Mutex<Option<oneshot::Sender<()>>>);

    #[derive(serde::Serialize)]
    pub struct Pairing {
        code: String,
        address: String,
        expires: u64,
    }

    #[tauri::command]
    pub fn lan_stop(lan: State<Lan>) -> Result<()> {
        lan.0.lock().map_err(|_| "无法停止配对")?.take();
        Ok(())
    }

    #[tauri::command]
    pub fn lan_start(app: tauri::AppHandle, lan: State<Lan>, graph_id: i64) -> Result<Pairing> {
        if app.state::<Database>().current_id()? != graph_id {
            return Err("当前图谱已切换".into());
        }
        let mut active = lan.0.lock().map_err(|_| "无法开启配对")?;
        // UDP connect selects an outbound interface without sending packets.
        let route = UdpSocket::bind("0.0.0.0:0").map_err(network)?;
        let ip = [
            "192.0.2.1:9",
            "192.168.1.1:9",
            "192.168.0.1:9",
            "10.0.0.1:9",
        ]
        .into_iter()
        .find_map(|target| {
            route.connect(target).ok()?;
            match route.local_addr().ok()?.ip() {
                std::net::IpAddr::V4(ip) if local(ip) && !ip.is_loopback() => Some(ip),
                _ => None,
            }
        })
        .ok_or("找不到局域网 IPv4 地址，请连接 Wi-Fi 并检查 VPN")?;
        let listener = std::net::TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0)).map_err(network)?;
        listener.set_nonblocking(true).map_err(network)?;
        let address = format!("{ip}:{}", listener.local_addr().map_err(network)?.port());
        let mut key = [0; 32];
        getrandom::fill(&mut key).map_err(|_| "无法生成配对密钥")?;
        let code = format!("lsf1:{address}:{}", URL_SAFE_NO_PAD.encode(key));
        let expires = (SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| "系统时间异常")?
            + TTL)
            .as_millis() as u64;
        let deadline = Instant::now() + TTL;
        let (stop, mut stopped) = oneshot::channel();
        *active = Some(stop);
        tauri::async_runtime::spawn(async move {
            let task = async {
                let listener = TcpListener::from_std(listener).map_err(network)?;
                let handle = app.clone();
                serve(listener, key, deadline, move |offer| async move {
                    tauri::async_runtime::spawn_blocking(move || {
                        sync::exchange(&handle.state::<Database>(), graph_id, &offer)
                    })
                    .await
                    .map_err(|e| e.to_string())?
                })
                .await
            };
            tokio::select! {
                biased;
                _ = &mut stopped => (),
                result = task => match result {
                    Ok(report) => { let _ = app.emit("lan-synced", report); }
                    Err(error) => { let _ = app.emit("lan-error", error); }
                }
            }
        });
        Ok(Pairing {
            code,
            address,
            expires,
        })
    }

    pub(super) async fn serve<F, Fut>(
        listener: TcpListener,
        key: [u8; 32],
        deadline: Instant,
        exchange: F,
    ) -> Result<Report>
    where
        F: FnOnce(Vec<u8>) -> Fut,
        Fut: Future<Output = Result<(Vec<u8>, Report)>>,
    {
        let (mut channel, offer) = tokio::time::timeout_at(deadline, async {
            loop {
                let (stream, addr) = listener.accept().await.map_err(network)?;
                if !matches!(addr.ip(), std::net::IpAddr::V4(ip) if local(ip)) {
                    continue;
                }
                let Ok(Ok(mut channel)) =
                    timeout(Duration::from_secs(5), Channel::open(stream, &key, false)).await
                else {
                    continue;
                };
                // Only a valid authenticated transport record can consume a code.
                if let Ok(Ok(offer)) = timeout(TRANSFER, channel.receive(LIMIT)).await {
                    break Ok::<_, String>((channel, offer));
                }
            }
        })
        .await
        .map_err(|_| "配对已过期，请重新开启")??;
        drop(listener);
        let (reply, report) = match exchange(offer).await {
            Ok(pair) if pair.0.len() <= LIMIT && !pair.0.is_empty() => pair,
            result => {
                let _ = timeout(Duration::from_secs(5), channel.send(&[])).await;
                return Err(result.err().unwrap_or_else(|| SIZE.into()));
            }
        };
        timeout(TRANSFER, async {
            channel.send(&reply).await?;
            if channel.receive(2).await? != b"ok" {
                return Err(AUTH.to_string());
            }
            Ok(report)
        })
        .await
        .map_err(|_| TIMEOUT)?
    }
}

#[cfg(all(test, desktop))]
mod tests {
    use super::*;
    use tokio::{net::TcpListener, time::Instant};

    #[test]
    fn only_local_addresses_and_full_keys() {
        let key = URL_SAFE_NO_PAD.encode([1; 32]);
        for addr in ["example.com:80", "1.1.1.1:80", "10.1.2.3:0"] {
            assert!(parse(&format!("lsf1:{addr}:{key}")).is_err());
        }
        assert!(parse("lsf1:192.168.1.1:80:secret").is_err());
        assert!(parse(&format!("lsf1:192.168.1.1:80:{key}")).is_ok());
    }

    #[tokio::test]
    async fn expired_listener_and_oversized_header() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let result = serve(listener, [1; 32], Instant::now(), |_| async {
            panic!("expired listener reached exchange")
        })
        .await;
        assert!(result.err().unwrap().contains("过期"));
        assert!(TcpStream::connect(addr).await.is_err());

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let stream = TcpStream::connect(listener.local_addr().unwrap())
            .await
            .unwrap();
        let peer = listener.accept().await.unwrap().0;
        let (client, server) = tokio::join!(
            Channel::open(stream, &[2; 32], true),
            Channel::open(peer, &[2; 32], false)
        );
        let (mut client, mut server) = (client.unwrap(), server.unwrap());
        let mut header = [0; 4 + TAG];
        client
            .noise
            .write_message(&u32::MAX.to_be_bytes(), &mut header)
            .unwrap();
        client.stream.write_all(&header).await.unwrap();
        assert_eq!(server.receive(LIMIT).await.unwrap_err(), SIZE);
    }

    #[tokio::test]
    async fn records_are_ordered_and_session_bound() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let key = [3; 32];
        let mut captured = [0; 4 + TAG];
        for first in [true, false] {
            let stream = TcpStream::connect(listener.local_addr().unwrap())
                .await
                .unwrap();
            let peer = listener.accept().await.unwrap().0;
            let (client, server) = tokio::join!(
                Channel::open(stream, &key, true),
                Channel::open(peer, &key, false)
            );
            let (mut client, mut server) = (client.unwrap(), server.unwrap());
            if first {
                client
                    .noise
                    .write_message(&0u32.to_be_bytes(), &mut captured)
                    .unwrap();
                client.stream.write_all(&captured).await.unwrap();
                assert!(server.receive(LIMIT).await.unwrap().is_empty());
            }
            client.stream.write_all(&captured).await.unwrap();
            assert_eq!(server.receive(LIMIT).await.unwrap_err(), AUTH);
        }
    }

    #[tokio::test]
    #[ignore = "requires a prepared Android emulator and LF_EMULATOR_SYNC=1"]
    async fn emulator_sync() {
        use std::{fs, io::Write, path::PathBuf};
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
        let mut cleanup = Cleanup {
            root: root.clone(),
            code: None,
        };
        let desktop = Database::new(root).unwrap();
        desktop.open().unwrap().batch(
            "INSERT INTO pages(title,title_lower) VALUES('电脑端同步验证','电脑端同步验证');
             INSERT INTO blocks(page_id,position,content) VALUES(last_insert_rowid(),0,'来自电脑端的测试笔记');"
        ).unwrap();
        let listener = TcpListener::bind("127.0.0.1:19086").await.unwrap();
        let mut key = [0; 32];
        getrandom::fill(&mut key).unwrap();
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .join(".agent");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("emulator-code.tmp");
        let mut file = fs::File::create_new(&path).unwrap();
        cleanup.code = Some(path);
        write!(file, "lsf1:10.0.2.2:19086:{}", URL_SAFE_NO_PAD.encode(key)).unwrap();
        drop(file);
        let deadline = Instant::now() + Duration::from_secs(90);
        tokio::time::timeout_at(
            deadline,
            serve(listener, key, deadline, |offer| {
                std::future::ready(sync::exchange(&desktop, 1, &offer))
            }),
        )
        .await
        .unwrap()
        .unwrap();
        let matches = desktop
            .open()
            .unwrap()
            .query(
                "SELECT 1 FROM blocks WHERE instr(content,'移动端重启验证') > 0",
                &[],
                |_| (),
            )
            .unwrap();
        assert!(!matches.is_empty(), "未收到移动端重启验证测试块");
    }

    #[tokio::test]
    async fn two_graphs_wrong_code_then_one_exchange() {
        let root = std::env::temp_dir().join(format!("logseq-lan-{}", getrandom::u64().unwrap()));
        let create = |name: &str| {
            let path = root.join(name);
            std::fs::create_dir_all(&path).unwrap();
            let db = Database::new(path).unwrap();
            db.open()
                .unwrap()
                .batch(&format!(
                    "INSERT INTO pages(title,title_lower) VALUES('{name}','{name}');
                 INSERT INTO blocks(page_id,position,content) VALUES(last_insert_rowid(),0,'{}');",
                    "同步".repeat(CHUNK / 3)
                ))
                .unwrap();
            db
        };
        let desktop = create("desktop");
        let mobile = create("mobile");
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let code = |byte: u8| format!("lsf1:{addr}:{}", URL_SAFE_NO_PAD.encode([byte; 32]));
        let offer = sync::offer(&mobile, 1).unwrap();
        let server = serve(
            listener,
            [7; 32],
            Instant::now() + Duration::from_secs(15),
            |offer| std::future::ready(sync::exchange(&desktop, 1, &offer)),
        );
        let client = async {
            assert!(dial(&code(8), &offer).await.is_err());
            let (mut channel, reply) = dial(&code(7), &offer).await.unwrap();
            sync::finish(&mobile, 1, &offer, &reply).unwrap();
            channel.send(b"ok").await.unwrap();
        };
        let (result, ()) = tokio::join!(server, client);
        result.unwrap();
        assert!(dial(&code(7), &offer).await.is_err());
        for db in [desktop, mobile] {
            let counts = db
                .open()
                .unwrap()
                .query(
                    "SELECT count(*) FROM pages WHERE title IN ('desktop','mobile')",
                    &[],
                    |row| row.int(0),
                )
                .unwrap();
            assert_eq!(counts, vec![2]);
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}
