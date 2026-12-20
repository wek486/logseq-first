//! Attachment exchange for LAN sync.
//!
//! Each side lists the images its live pages reference. A receiver fetches only
//! content it does not have, writes it to a private temporary file, verifies size,
//! SHA-256 and image type, and only then moves it into place and registers it.
//! An existing file is never overwritten. Files that finished before an
//! interruption stay; the next sync only asks for what is still missing.
use super::*;
use crate::assets::{image_format, sha256::hex_digest_reader};
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    fs,
    io::{Read, Write},
};

pub(super) const FILE_LIMIT: u64 = 64 * 1024 * 1024;
pub(super) const CHUNK: usize = 1024 * 1024;
const MANIFEST_LIMIT: usize = 100_000;
const EXTENSIONS: [&str; 5] = ["png", "jpg", "gif", "webp", "bmp"];

static REFERENCE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"assets/(?:[0-9a-f]{64}|[0-9a-f]{12})\.[A-Za-z0-9]{1,8}").expect("valid asset regex")
});

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[serde(deny_unknown_fields)]
pub(super) struct Asset {
    pub path: String,
    pub sha256: String,
    pub size: u64,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct AssetReport {
    pub received: usize,
    pub sent: usize,
    /// Present on disk from another graph: verified and registered without transfer.
    pub linked: usize,
    pub failed: usize,
    /// Invalid entries, name clashes or files the peer could not provide.
    pub skipped: usize,
}

fn io<T>(r: std::io::Result<T>) -> Result<T> {
    r.map_err(|e| e.to_string())
}

/// Only content-addressed image names produced by this app are accepted.
pub(super) fn valid(a: &Asset) -> bool {
    let Some((stem, ext)) = a.path.strip_prefix("assets/").and_then(|s| s.split_once('.')) else {
        return false;
    };
    let lower_hex = |s: &str| s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    a.sha256.len() == 64
        && lower_hex(&a.sha256)
        && matches!(stem.len(), 12 | 64)
        && lower_hex(stem)
        && a.sha256.starts_with(stem)
        && EXTENSIONS.contains(&ext)
        && (1..=FILE_LIMIT).contains(&a.size)
}

fn matches(path: &Path, a: &Asset) -> Result<bool> {
    match fs::metadata(path) {
        Ok(m) if m.is_file() && m.len() == a.size => {
            Ok(io(hex_digest_reader(io(fs::File::open(path))?))? == a.sha256)
        }
        Ok(_) => Ok(false),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.to_string()),
    }
}

fn sniff(path: &Path, a: &Asset) -> Result<&'static str> {
    let mut head = [0u8; 16];
    let mut file = io(fs::File::open(path))?;
    let n = io(file.read(&mut head))?;
    let (ext, mime) = image_format(&head[..n])?;
    if !a.path.ends_with(&format!(".{ext}")) {
        return Err("附件类型与文件名不符".into());
    }
    Ok(mime)
}

fn graph_db(database: &Database, graph: i64) -> Result<Db> {
    Db::open(&backup::checked_path(database, graph)?)
}

/// Images referenced by live pages of the graph that this device can provide.
pub(super) fn manifest(database: &Database, graph: i64) -> Result<Vec<Asset>> {
    let db = graph_db(database, graph)?;
    let mut referenced = BTreeSet::new();
    for content in db.query(
        "SELECT b.content FROM blocks b JOIN active_pages p ON p.id=b.page_id WHERE instr(b.content,'assets/')>0",
        &[],
        |r| r.text(0).unwrap_or_default(),
    )? {
        referenced.extend(REFERENCE.find_iter(&content).map(|m| m.as_str().to_string()));
    }
    let mut list = Vec::new();
    for (path, sha256, size) in db.query("SELECT rel_path,sha256,size_bytes FROM assets", &[], |r| {
        (r.text(0).unwrap_or_default(), r.text(1).unwrap_or_default(), r.int(2))
    })? {
        let a = Asset { path, sha256: sha256.to_ascii_lowercase(), size: size.max(0) as u64 };
        if !referenced.contains(&a.path) || !valid(&a) {
            continue;
        }
        if fs::metadata(database.asset_root().join(&a.path)).is_ok_and(|m| m.is_file() && m.len() == a.size) {
            list.push(a);
        }
    }
    list.sort();
    Ok(list)
}

fn register(db: &Db, a: &Asset, mime: &str) -> Result<()> {
    db.transaction(|| {
        let same: Vec<String> = db.query(
            "SELECT rel_path FROM assets WHERE sha256=?1 OR rel_path=?2",
            &[Text(&a.sha256), Text(&a.path)],
            |r| r.text(0).unwrap_or_default(),
        )?;
        if same.iter().any(|p| p != &a.path) {
            return Err("附件名称冲突，未登记".into());
        }
        if same.is_empty() {
            db.execute(
                "INSERT INTO assets(rel_path,mime,size_bytes,sha256) VALUES(?1,?2,?3,?4)",
                &[Text(&a.path), Text(mime), Int(a.size as i64), Text(&a.sha256)],
            )?;
        }
        Ok(())
    })
}

pub(super) struct Plan {
    pub want: Vec<Asset>,
    pub linked: usize,
    pub skipped: usize,
}

/// Decide what to fetch from the peer's manifest.
pub(super) fn plan(database: &Database, graph: i64, remote: &[Asset]) -> Result<Plan> {
    if remote.len() > MANIFEST_LIMIT {
        return Err("附件清单过大".into());
    }
    let db = graph_db(database, graph)?;
    let mut plan = Plan { want: vec![], linked: 0, skipped: 0 };
    let mut seen = BTreeSet::new();
    for a in remote {
        if !valid(a) || !seen.insert(a.sha256.clone()) {
            plan.skipped += 1;
            continue;
        }
        let live = database.asset_root().join(&a.path);
        let rows = db.query(
            "SELECT rel_path,sha256 FROM assets WHERE sha256=?1 OR rel_path=?2",
            &[Text(&a.sha256), Text(&a.path)],
            |r| (r.text(0).unwrap_or_default(), r.text(1).unwrap_or_default().to_ascii_lowercase()),
        )?;
        if rows.iter().any(|(p, h)| p != &a.path || h != &a.sha256) {
            plan.skipped += 1;
            continue;
        }
        if !rows.is_empty() {
            // Registered here already. Trust a file of the right size instead of
            // hashing every image on every sync; fetch it again only if it is gone.
            match fs::metadata(&live) {
                Ok(m) if m.is_file() && m.len() == a.size => {}
                Ok(_) => plan.skipped += 1,
                Err(_) => plan.want.push(a.clone()),
            }
            continue;
        }
        if matches(&live, a)? {
            // Same bytes already stored for another graph on this device.
            match sniff(&live, a).and_then(|mime| register(&db, a, mime)) {
                Ok(()) => plan.linked += 1,
                Err(_) => plan.skipped += 1,
            }
            continue;
        }
        if live.exists() {
            // A different file holds this name. Never overwrite it.
            plan.skipped += 1;
            continue;
        }
        plan.want.push(a.clone());
    }
    Ok(plan)
}

/// Open a registered, verified file for sending.
pub(super) fn open(database: &Database, graph: i64, sha256: &str) -> Result<(Asset, fs::File)> {
    let db = graph_db(database, graph)?;
    let (path, size) = db
        .query("SELECT rel_path,size_bytes FROM assets WHERE sha256=?1", &[Text(sha256)], |r| {
            (r.text(0).unwrap_or_default(), r.int(1))
        })?
        .pop()
        .ok_or("附件不存在")?;
    let a = Asset { path, sha256: sha256.to_string(), size: size.max(0) as u64 };
    let live = database.asset_root().join(&a.path);
    if !valid(&a) || !matches(&live, &a)? {
        return Err("本机附件已损坏或缺失".into());
    }
    Ok((a, io(fs::File::open(live))?))
}

pub(super) struct Incoming {
    asset: Asset,
    tmp: PathBuf,
    file: Option<fs::File>,
    written: u64,
}

impl Incoming {
    pub fn begin(database: &Database, a: &Asset) -> Result<Self> {
        let dir = database.asset_root().join("assets");
        io(fs::create_dir_all(&dir))?;
        let tmp = dir.join(format!(".sync-{}.part", a.sha256));
        let _ = fs::remove_file(&tmp);
        let file = io(fs::OpenOptions::new().write(true).create_new(true).open(&tmp))?;
        Ok(Self { asset: a.clone(), tmp, file: Some(file), written: 0 })
    }

    pub fn remaining(&self) -> u64 {
        self.asset.size - self.written
    }

    pub fn write(&mut self, chunk: &[u8]) -> Result<()> {
        if chunk.len() as u64 > self.remaining() {
            return Err("附件长度不符".into());
        }
        io(self.file.as_mut().ok_or("附件已关闭")?.write_all(chunk))?;
        self.written += chunk.len() as u64;
        Ok(())
    }

    /// Verify, then publish without replacing anything that already exists.
    pub fn commit(mut self, database: &Database, graph: i64) -> Result<()> {
        let file = self.file.take().ok_or("附件已关闭")?;
        io(file.sync_all())?;
        drop(file);
        let a = &self.asset;
        if self.written != a.size || !matches(&self.tmp, a)? {
            return Err(format!("附件校验失败 {}", a.path));
        }
        let mime = sniff(&self.tmp, a)?;
        let db = graph_db(database, graph)?;
        let live = database.asset_root().join(&a.path);
        if live.exists() {
            if !matches(&live, a)? {
                return Err(format!("本机已有同名文件，未覆盖 {}", a.path));
            }
        } else {
            io(fs::rename(&self.tmp, &live))?;
        }
        register(&db, a, mime)
    }
}

impl Drop for Incoming {
    fn drop(&mut self) {
        drop(self.file.take());
        let _ = fs::remove_file(&self.tmp);
    }
}

/// Read one chunk for sending.
pub(super) fn read_chunk(file: &mut fs::File, remaining: u64) -> Result<Vec<u8>> {
    let mut buf = vec![0; remaining.min(CHUNK as u64) as usize];
    io(file.read_exact(&mut buf))?;
    Ok(buf)
}

/// Index a manifest by content hash.
pub(super) fn by_sha(list: &[Asset]) -> BTreeMap<&str, &Asset> {
    list.iter().map(|a| (a.sha256.as_str(), a)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) const PNG: &[u8] = b"\x89PNG\r\n\x1a\n-test-image-bytes";

    pub(crate) fn temp(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("lf-files-{name}-{}", devices::tests::getrandom_u64()));
        fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn plan_links_existing_files_and_never_overwrites() -> Result<()> {
        let root = temp("plan");
        let result = (|| {
            let db = Database::new(root.clone())?;
            let path = crate::assets::save_image(&db.open()?, db.asset_root(), PNG)?;
            let page = find_or_create_page(&db.open()?, "图")?.id;
            let block = insert_block(&db.open()?, page, None, None)?;
            save_block(&db.open()?, block.id, &format!("![]({path})"), false, None)?;
            let list = manifest(&db, 1)?;
            assert_eq!(list.len(), 1);
            assert!(valid(&list[0]));
            // Second graph on the same device: same bytes are linked, not transferred.
            let other = graphs::create_initialized(&db, "第二", None, |_| Ok(()))?;
            graphs::switch_graph(&db, other)?;
            let p = plan(&db, other, &list)?;
            assert_eq!((p.want.len(), p.linked), (0, 1));
            // A clashing local file is not replaced, and invalid names are refused.
            let mut fake = list[0].clone();
            fake.sha256 = format!("{}{}", &fake.sha256[..12], "0".repeat(52));
            let mut bad = list[0].clone();
            bad.path = "assets/../x.png".into();
            let p = plan(&db, other, &[fake.clone(), bad])?;
            assert_eq!((p.want.len(), p.skipped), (0, 2));
            // A corrupt download is discarded and leaves no file behind.
            let mut missing = list[0].clone();
            missing.path = format!("assets/{}.png", "a".repeat(12));
            missing.sha256 = format!("{}{}", "a".repeat(12), "b".repeat(52));
            let mut incoming = Incoming::begin(&db, &missing)?;
            incoming.write(&PNG[..missing.size.min(PNG.len() as u64) as usize])?;
            assert!(incoming.commit(&db, other).is_err());
            assert!(!db.asset_root().join(&missing.path).exists());
            Ok(())
        })();
        let _ = fs::remove_dir_all(root);
        result
    }
}
