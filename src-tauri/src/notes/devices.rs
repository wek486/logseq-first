//! Long-term device identity and the list of trusted peers.
//!
//! Both live in the registry database (graphs.sqlite3), never in a note graph, so
//! trust survives graph switches and never travels inside backups or exports.
//! The private key is kept outside SQLite: Windows Credential Manager on the
//! desktop, an app-private file on Android. One-time pairing codes are never stored.
use super::*;
use crate::assets::sha256::hex_digest_reader;
use serde::Deserialize;
use std::time::{SystemTime, UNIX_EPOCH};

pub(super) const KEY: usize = 32;
const NOISE: &str = "Noise_IK_25519_ChaChaPoly_BLAKE2s";

pub(super) struct Identity {
    pub id: String,
    pub name: String,
    pub private: [u8; KEY],
    pub public: [u8; KEY],
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Trusted {
    pub id: String,
    pub name: String,
    pub role: String,
    #[serde(skip)]
    pub public: [u8; KEY],
    pub address: Option<String>,
    #[serde(skip)]
    pub local_graph: Option<String>,
    #[serde(skip)]
    pub remote_graph: Option<String>,
    pub remote_graph_name: Option<String>,
    pub auto: bool,
    pub paired_at: i64,
    pub last_sync_at: Option<i64>,
    pub last_error: Option<String>,
}

pub(super) fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or_default()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
fn unhex(text: &str) -> Option<[u8; KEY]> {
    if text.len() != KEY * 2 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut out = [0; KEY];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

/// A device id is derived from its public key, so a peer cannot claim someone else's id.
pub(super) fn device_id(public: &[u8; KEY]) -> String {
    hex_digest_reader(&public[..]).expect("reading a byte slice")[..32].to_string()
}

fn registry(database: &Database) -> Result<Db> {
    let db = database.registry()?;
    db.batch(
        "CREATE TABLE IF NOT EXISTS device_identity(
            singleton INTEGER PRIMARY KEY CHECK(singleton=1),
            public TEXT NOT NULL, name TEXT NOT NULL, created_at INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS trusted_devices(
            id TEXT PRIMARY KEY, name TEXT NOT NULL, public TEXT NOT NULL UNIQUE,
            role TEXT NOT NULL CHECK(role IN ('phone','computer')),
            address TEXT, local_graph TEXT, remote_graph TEXT, remote_graph_name TEXT,
            auto INTEGER NOT NULL DEFAULT 1, paired_at INTEGER NOT NULL,
            last_sync_at INTEGER, last_error TEXT);
         CREATE TABLE IF NOT EXISTS lan_settings(
            singleton INTEGER PRIMARY KEY CHECK(singleton=1),
            listen INTEGER NOT NULL DEFAULT 1, port INTEGER);
         INSERT OR IGNORE INTO lan_settings(singleton) VALUES(1);",
    )?;
    Ok(db)
}

// ---- secret storage -------------------------------------------------------

#[cfg(all(desktop, not(test)))]
mod secret {
    use super::*;
    fn entry(root: &Path) -> Result<keyring::Entry> {
        // One credential per data directory, so isolated test instances never share keys.
        let tag = hex_digest_reader(root.to_string_lossy().as_bytes()).map_err(|e| e.to_string())?;
        keyring::Entry::new("logseq-first-device", &format!("device-{}", &tag[..16]))
            .map_err(|e| format!("无法打开系统凭据管理器：{e}"))
    }
    pub fn load(root: &Path) -> Result<Option<[u8; KEY]>> {
        match entry(root)?.get_password() {
            Ok(text) => Ok(unhex(text.trim())),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(format!("无法读取设备密钥：{e}")),
        }
    }
    pub fn store(root: &Path, key: &[u8; KEY]) -> Result<()> {
        entry(root)?
            .set_password(&hex(key))
            .map_err(|e| format!("无法保存设备密钥：{e}"))
    }
}

#[cfg(any(mobile, test))]
mod secret {
    //! Android keeps app data private to the app; allowBackup is off in the manifest.
    use super::*;
    use std::fs;
    fn path(root: &Path) -> PathBuf {
        root.join("device.key")
    }
    pub fn load(root: &Path) -> Result<Option<[u8; KEY]>> {
        match fs::read_to_string(path(root)) {
            Ok(text) => Ok(unhex(text.trim())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("无法读取设备密钥：{e}")),
        }
    }
    pub fn store(root: &Path, key: &[u8; KEY]) -> Result<()> {
        let tmp = root.join("device.key.part");
        fs::write(&tmp, hex(key))
            .and_then(|()| fs::rename(&tmp, path(root)))
            .map_err(|e| format!("无法保存设备密钥：{e}"))
    }
}

fn default_name() -> String {
    #[cfg(desktop)]
    {
        let host = std::env::var("COMPUTERNAME")
            .or_else(|_| std::env::var("HOSTNAME"))
            .unwrap_or_default();
        let host: String = host.chars().filter(|c| !c.is_control()).take(40).collect();
        if host.is_empty() { "电脑".into() } else { format!("电脑 {host}") }
    }
    #[cfg(mobile)]
    {
        "Android 手机".into()
    }
}

/// Load the identity, creating it on first use. If the stored secret was lost,
/// a new identity is created and old trust entries are dropped: peers must re-pair.
pub(super) fn identity(database: &Database) -> Result<Identity> {
    let db = registry(database)?;
    let row = db
        .query("SELECT public,name FROM device_identity", &[], |r| {
            (r.text(0).unwrap_or_default(), r.text(1).unwrap_or_default())
        })?
        .pop();
    let secret = secret::load(database.asset_root())?;
    if let (Some((public, name)), Some(private)) = (&row, secret)
        && let Some(public) = unhex(public)
    {
        return Ok(Identity { id: device_id(&public), name: name.clone(), private, public });
    }
    let pair = snow::Builder::new(NOISE.parse().map_err(|_| "无法生成设备密钥")?)
        .generate_keypair()
        .map_err(|_| "无法生成设备密钥")?;
    let private: [u8; KEY] = pair.private.as_slice().try_into().map_err(|_| "无法生成设备密钥")?;
    let public: [u8; KEY] = pair.public.as_slice().try_into().map_err(|_| "无法生成设备密钥")?;
    secret::store(database.asset_root(), &private)?;
    let name = row.map(|r| r.1).unwrap_or_else(default_name);
    db.transaction(|| {
        db.execute("DELETE FROM trusted_devices", &[])?;
        db.execute(
            "INSERT INTO device_identity(singleton,public,name,created_at) VALUES(1,?1,?2,?3)
             ON CONFLICT(singleton) DO UPDATE SET public=excluded.public",
            &[Text(&hex(&public)), Text(&name), Int(now())],
        )
    })?;
    Ok(Identity { id: device_id(&public), name, private, public })
}

fn read(r: crate::sqlite::Row<'_>) -> Option<Trusted> {
    Some(Trusted {
        id: r.text(0)?,
        name: r.text(1)?,
        public: unhex(&r.text(2)?)?,
        role: r.text(3)?,
        address: r.text(4),
        local_graph: r.text(5),
        remote_graph: r.text(6),
        remote_graph_name: r.text(7),
        auto: r.int(8) != 0,
        paired_at: r.int(9),
        last_sync_at: r.optional_int(10),
        last_error: r.text(11),
    })
}
const COLUMNS: &str = "id,name,public,role,address,local_graph,remote_graph,remote_graph_name,auto,paired_at,last_sync_at,last_error";

pub(super) fn trusted(database: &Database) -> Result<Vec<Trusted>> {
    Ok(registry(database)?
        .query(&format!("SELECT {COLUMNS} FROM trusted_devices ORDER BY paired_at"), &[], read)?
        .into_iter()
        .flatten()
        .collect())
}

pub(super) fn find(database: &Database, id: &str) -> Result<Option<Trusted>> {
    Ok(trusted(database)?.into_iter().find(|d| d.id == id))
}

#[cfg(desktop)]
pub(super) fn authorize(database: &Database, public: &[u8]) -> Option<Trusted> {
    let public: [u8; KEY] = public.try_into().ok()?;
    trusted(database).ok()?.into_iter().find(|d| d.role == "phone" && d.public == public)
}

pub(super) struct Peer<'a> {
    pub public: &'a [u8; KEY],
    pub name: &'a str,
    pub role: &'a str,
    pub address: Option<&'a str>,
    pub local_graph: Option<&'a str>,
    pub remote_graph: Option<&'a str>,
    pub remote_graph_name: Option<&'a str>,
}

/// Re-pairing the same device keeps its id and refreshes the rest.
pub(super) fn remember(database: &Database, peer: Peer<'_>) -> Result<String> {
    let id = device_id(peer.public);
    let name: String = peer.name.chars().filter(|c| !c.is_control()).take(60).collect();
    let name = if name.trim().is_empty() { "未命名设备".to_string() } else { name.trim().to_string() };
    registry(database)?.execute(
        "INSERT INTO trusted_devices(id,name,public,role,address,local_graph,remote_graph,remote_graph_name,paired_at)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)
         ON CONFLICT(id) DO UPDATE SET name=excluded.name,role=excluded.role,address=excluded.address,
           local_graph=excluded.local_graph,remote_graph=excluded.remote_graph,
           remote_graph_name=excluded.remote_graph_name,last_error=NULL",
        &[
            Text(&id),
            Text(&name),
            Text(&hex(peer.public)),
            Text(peer.role),
            peer.address.map_or(Null, Text),
            peer.local_graph.map_or(Null, Text),
            peer.remote_graph.map_or(Null, Text),
            peer.remote_graph_name.map_or(Null, Text),
            Int(now()),
        ],
    )?;
    Ok(id)
}

pub(super) fn record(
    database: &Database,
    id: &str,
    result: std::result::Result<(), &str>,
    address: Option<&str>,
    graphs: Option<(&str, &str, &str)>,
) -> Result<()> {
    let db = registry(database)?;
    match result {
        Ok(()) => db.execute(
            "UPDATE trusted_devices SET last_sync_at=?2,last_error=NULL WHERE id=?1",
            &[Text(id), Int(now())],
        )?,
        Err(error) => db.execute(
            "UPDATE trusted_devices SET last_error=?2 WHERE id=?1",
            &[Text(id), Text(error)],
        )?,
    }
    if let Some(address) = address {
        db.execute("UPDATE trusted_devices SET address=?2 WHERE id=?1", &[Text(id), Text(address)])?;
    }
    if let Some((local, remote, name)) = graphs {
        db.execute(
            "UPDATE trusted_devices SET local_graph=?2,remote_graph=?3,remote_graph_name=?4 WHERE id=?1",
            &[Text(id), Text(local), Text(remote), Text(name)],
        )?;
    }
    Ok(())
}

pub(super) fn listen_settings(database: &Database) -> Result<(bool, Option<u16>)> {
    Ok(registry(database)?
        .query("SELECT listen,port FROM lan_settings", &[], |r| {
            (r.int(0) != 0, r.optional_int(1).and_then(|p| u16::try_from(p).ok()))
        })?
        .pop()
        .unwrap_or((true, None)))
}

#[cfg(desktop)]
pub(super) fn save_port(database: &Database, port: u16) -> Result<()> {
    registry(database)?.execute("UPDATE lan_settings SET port=?1", &[Int(port.into())])
}

#[derive(Serialize)]
pub struct Devices {
    id: String,
    name: String,
    listen: bool,
    devices: Vec<Trusted>,
}

#[tauri::command]
pub async fn list_devices(app: tauri::AppHandle) -> Result<Devices> {
    use tauri::Manager;
    tauri::async_runtime::spawn_blocking(move || {
        let database = app.state::<Database>();
        let me = identity(&database)?;
        Ok(Devices {
            id: me.id,
            name: me.name,
            listen: listen_settings(&database)?.0,
            devices: trusted(&database)?,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Revoking deletes the peer's key; its next handshake fails before any data is read.
#[tauri::command]
pub fn revoke_device(app: tauri::AppHandle, id: String) -> Result<()> {
    use tauri::Manager;
    let database = app.state::<Database>();
    registry(&database)?.execute("DELETE FROM trusted_devices WHERE id=?1", &[Text(&id)])?;
    #[cfg(desktop)]
    lan::refresh(&app);
    Ok(())
}

#[tauri::command]
pub fn set_device_auto(database: State<Database>, id: String, auto: bool) -> Result<()> {
    registry(&database)?.execute(
        "UPDATE trusted_devices SET auto=?2 WHERE id=?1",
        &[Text(&id), Int(auto.into())],
    )
}

#[tauri::command]
pub fn rename_this_device(database: State<Database>, name: String) -> Result<()> {
    let name: String = name.trim().chars().filter(|c| !c.is_control()).take(60).collect();
    if name.is_empty() {
        return Err("请输入设备名称".into());
    }
    identity(&database)?;
    registry(&database)?.execute("UPDATE device_identity SET name=?1", &[Text(&name)])
}

#[cfg(desktop)]
#[tauri::command]
pub fn set_lan_listen(app: tauri::AppHandle, listen: bool) -> Result<()> {
    use tauri::Manager;
    registry(&app.state::<Database>())?
        .execute("UPDATE lan_settings SET listen=?1", &[Int(listen.into())])?;
    lan::refresh(&app);
    Ok(())
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    #[test]
    fn identity_is_stable_and_trust_can_be_revoked() -> Result<()> {
        let root = std::env::temp_dir().join(format!("lf-devices-{}", getrandom_u64()));
        std::fs::create_dir_all(&root).map_err(|e| e.to_string())?;
        let result = (|| {
            let db = Database::new(root.clone())?;
            let a = identity(&db)?;
            let b = identity(&db)?;
            assert_eq!((a.id.clone(), a.public), (b.id.clone(), b.public));
            assert_eq!(a.id, device_id(&a.public));
            let peer = [9u8; KEY];
            let id = remember(&db, Peer {
                public: &peer, name: "手机\u{7}", role: "phone", address: None,
                local_graph: None, remote_graph: None, remote_graph_name: None,
            })?;
            assert_eq!(find(&db, &id)?.unwrap().name, "手机");
            assert!(authorize(&db, &peer).is_some());
            assert!(authorize(&db, &[8u8; KEY]).is_none());
            registry(&db)?.execute("DELETE FROM trusted_devices WHERE id=?1", &[Text(&id)])?;
            assert!(authorize(&db, &peer).is_none());
            // Losing the secret creates a new identity and forgets old trust.
            remember(&db, Peer {
                public: &peer, name: "手机", role: "phone", address: None,
                local_graph: None, remote_graph: None, remote_graph_name: None,
            })?;
            std::fs::remove_file(root.join("device.key")).map_err(|e| e.to_string())?;
            let c = identity(&db)?;
            assert_ne!(c.public, a.public);
            assert!(trusted(&db)?.is_empty());
            Ok(())
        })();
        let _ = std::fs::remove_dir_all(root);
        result
    }

    pub(crate) fn getrandom_u64() -> u64 {
        let pair = snow::Builder::new(NOISE.parse().unwrap()).generate_keypair().unwrap();
        u64::from_le_bytes(pair.public[..8].try_into().unwrap())
    }
}
