//! A session's files to a sync's objects and back.

use std::collections::{BTreeMap, HashMap};

use crate::{
    Error, FORMAT, Kind, Sealing, chunk, images,
    manifest::{FileEntry, Format, Manifest},
};

/// How hard pieces are compressed: a turn's pieces take milliseconds.
const LEVEL: i32 = 3;
/// The largest a piece may be restored: a cut piece is at most 4 MB.
const MOST_PIECE: usize = 8 << 20;
/// The largest a manifest may be restored.
const MOST_MANIFEST: usize = 64 << 20;

/// A file of a session.
#[derive(Clone, PartialEq, Eq)]
pub struct File {
    /// Its name in the session, e.g. `session.jsonl`.
    pub path: String,
    pub bytes: Vec<u8>,
}

impl std::fmt::Debug for File {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("File").field("path", &self.path).field("bytes", &self.bytes.len()).finish()
    }
}

/// An object a sync names.
#[derive(Clone, PartialEq, Eq)]
pub struct Object {
    /// Its path in the sync's tree: `p/<name>` or `i/<name>`.
    pub path: String,
    /// Its bytes; `None` where the store has it already.
    pub bytes: Option<Vec<u8>>,
}

impl std::fmt::Debug for Object {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let bytes = self.bytes.as_ref().map(Vec::len);
        f.debug_struct("Object").field("path", &self.path).field("bytes", &bytes).finish()
    }
}

/// What a sync stores.
#[derive(Debug, Clone)]
pub struct Packed {
    /// The sealed manifest.
    pub manifest: Vec<u8>,
    /// Every object the manifest names, each once.
    pub objects: Vec<Object>,
}

impl Packed {
    /// The bytes of the objects the store doesn't have yet.
    #[must_use]
    pub fn new_bytes(&self) -> usize {
        self.objects.iter().filter_map(|object| object.bytes.as_ref()).map(Vec::len).sum()
    }
}

/// `files` as a sync sealed with `sealing`, to be kept at `place` (its
/// ref and version). Objects `stored` says the store has are named
/// without their bytes, and not compressed or sealed again.
pub fn pack(
    files: &[File],
    sealing: &Sealing,
    place: &str,
    stored: impl Fn(&str) -> bool,
) -> Packed {
    let mut objects = BTreeMap::new();
    let mut add = |kind: Kind, content: &[u8], seal: &dyn Fn(&[u8]) -> Vec<u8>| {
        let name = sealing.name(kind, content);
        let path = object_path(kind, &name);
        objects.entry(path.clone()).or_insert_with(|| {
            let bytes = (!stored(&path)).then(|| sealing.seal(kind, &name, &seal(content)));
            Object { path, bytes }
        });
        name
    };
    let mut entries = Vec::with_capacity(files.len());
    for file in files {
        let (rest, taken) =
            images::take(&file.bytes, |bytes| add(Kind::Image, &bytes, &<[u8]>::to_vec));
        let images = taken.into_iter().map(|(at, name)| (at as u64, name)).collect();
        let pieces = chunk::cut(&rest)
            .into_iter()
            .map(|range| add(Kind::Piece, &rest[range], &compress))
            .collect();
        entries.push(FileEntry {
            path: file.path.clone(),
            size: file.bytes.len() as u64,
            pieces,
            images,
        });
    }
    let manifest = Manifest { format: FORMAT, files: entries };
    let json = serde_json::to_vec(&manifest).expect("a manifest is JSON");
    Packed {
        manifest: sealing.seal_document(Kind::Manifest, place, &compress(&json)),
        objects: objects.into_values().collect(),
    }
}

/// The files of the sync whose sealed manifest is `manifest`, kept at
/// `place`; `load` gives the bytes of an object by its path.
pub fn unpack(
    manifest: &[u8],
    sealing: &Sealing,
    place: &str,
    mut load: impl FnMut(&str) -> Option<Vec<u8>>,
) -> Result<Vec<File>, Error> {
    let json = sealing.open_document(Kind::Manifest, place, manifest)?;
    let json = decompress(&json, MOST_MANIFEST).ok_or_else(|| malformed("the manifest"))?;
    let format: Format = serde_json::from_slice(&json).map_err(|_| malformed("the manifest"))?;
    if format.format > FORMAT {
        return Err(Error::Format(format.format));
    }
    let manifest: Manifest =
        serde_json::from_slice(&json).map_err(|_| malformed("the manifest"))?;
    let mut open = |kind: Kind, name: &str| -> Result<Vec<u8>, Error> {
        let path = object_path(kind, name);
        let sealed = load(&path).ok_or_else(|| Error::Missing(path.clone()))?;
        let content = sealing.open(kind, name, &sealed)?;
        let content = match kind {
            Kind::Piece => decompress(&content, MOST_PIECE).ok_or_else(|| malformed(&path))?,
            _ => content,
        };
        // The name is the content's: anything else is not floon's.
        if sealing.name(kind, &content) == name { Ok(content) } else { Err(malformed(&path)) }
    };
    let mut images: HashMap<String, Vec<u8>> = HashMap::new();
    let mut files = Vec::with_capacity(manifest.files.len());
    for entry in manifest.files {
        let mut rest = Vec::new();
        for name in &entry.pieces {
            rest.extend(open(Kind::Piece, name)?);
        }
        for (_, name) in &entry.images {
            if !images.contains_key(name) {
                let bytes = open(Kind::Image, name)?;
                images.insert(name.clone(), bytes);
            }
        }
        let taken = entry
            .images
            .iter()
            .map(|(at, name)| Some((usize::try_from(*at).ok()?, images[name].as_slice())))
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| malformed(&entry.path))?;
        let bytes = images::put_back(&rest, &taken).ok_or_else(|| malformed(&entry.path))?;
        if bytes.len() as u64 != entry.size {
            return Err(malformed(&entry.path));
        }
        files.push(File { path: entry.path, bytes });
    }
    Ok(files)
}

fn object_path(kind: Kind, name: &str) -> String {
    match kind {
        Kind::Image => format!("i/{name}"),
        _ => format!("p/{name}"),
    }
}

fn compress(bytes: &[u8]) -> Vec<u8> {
    zstd::bulk::compress(bytes, LEVEL).expect("compressing fits in memory")
}

/// `bytes` decompressed, if they are no more than `most`.
fn decompress(bytes: &[u8], most: usize) -> Option<Vec<u8>> {
    zstd::bulk::decompress(bytes, most).ok()
}

fn malformed(what: &str) -> Error {
    Error::Malformed(what.to_owned())
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use base64::{Engine as _, engine::general_purpose::STANDARD};

    use super::*;
    use crate::{SyncKey, images::tests::png};

    const PLACE: &str = "refs/floon/me/p/s/v1";

    fn sealing() -> Sealing {
        Sealing::private(&SyncKey::from_bytes([3; 32]))
    }

    /// A session's lines, with `images` pasted in each twice.
    fn session(lines: usize, images: &[Vec<u8>]) -> Vec<u8> {
        let mut out = Vec::new();
        for n in 0..lines {
            out.extend(
                format!("{{\"n\":{n},\"text\":\"line {n} of a session, {}\"}}\n", n * 7919).bytes(),
            );
            if let Some(image) = images.get(n % 50) {
                let base64 = STANDARD.encode(image);
                out.extend(format!("{{\"image\":\"{base64}\",\"result\":\"{base64}\"}}\n").bytes());
            }
        }
        out
    }

    fn store(packed: &Packed, into: &mut HashMap<String, Vec<u8>>) {
        for object in &packed.objects {
            if let Some(bytes) = &object.bytes {
                into.insert(object.path.clone(), bytes.clone());
            }
        }
    }

    fn files() -> Vec<File> {
        let images: Vec<Vec<u8>> = (0..3).map(|seed| png(20_000, seed)).collect();
        vec![
            File { path: "session.jsonl".to_owned(), bytes: session(60_000, &images) },
            File { path: "files/tool-results/a.txt".to_owned(), bytes: b"output".to_vec() },
            File { path: "empty".to_owned(), bytes: Vec::new() },
        ]
    }

    #[test]
    fn a_session_is_restored_byte_for_byte() {
        let files = files();
        let sealing = sealing();
        let packed = pack(&files, &sealing, PLACE, |_| false);
        let images = packed.objects.iter().filter(|o| o.path.starts_with("i/")).count();
        assert_eq!(images, 3, "each image once");
        let mut objects = HashMap::new();
        store(&packed, &mut objects);
        let restored = unpack(&packed.manifest, &sealing, PLACE, |path| objects.get(path).cloned());
        assert_eq!(restored.unwrap(), files);
    }

    #[test]
    fn a_sync_after_a_turn_stores_little() {
        let mut files = files();
        let sealing = sealing();
        let first = pack(&files, &sealing, PLACE, |_| false);
        let mut objects = HashMap::new();
        store(&first, &mut objects);

        files[0].bytes.extend(session(300, &[png(9_000, 9)]));
        let second = pack(&files, &sealing, PLACE, |path| objects.contains_key(path));
        let new: Vec<_> = second.objects.iter().filter(|o| o.bytes.is_some()).collect();
        // The last piece, grown, and the turn's image.
        assert!(new.len() <= 3, "{new:?}");
        assert!(second.new_bytes() < first.new_bytes() / 2);
        store(&second, &mut objects);
        let restored = unpack(&second.manifest, &sealing, PLACE, |path| objects.get(path).cloned());
        assert_eq!(restored.unwrap(), files);
    }

    #[test]
    fn nothing_is_restored_from_what_is_not_as_sealed() {
        let files = files();
        let sealing = sealing();
        let packed = pack(&files, &sealing, PLACE, |_| false);
        let mut objects = HashMap::new();
        store(&packed, &mut objects);
        let open = |objects: &HashMap<String, Vec<u8>>, place: &str, sealing: &Sealing| {
            unpack(&packed.manifest, sealing, place, |path| objects.get(path).cloned())
        };

        assert!(matches!(open(&objects, "refs/elsewhere", &sealing), Err(Error::Sealed(_))));
        let stranger = Sealing::private(&SyncKey::from_bytes([4; 32]));
        assert!(matches!(open(&objects, PLACE, &stranger), Err(Error::Sealed(_))));

        let mut swapped = objects.clone();
        let pieces: Vec<String> = swapped.keys().filter(|p| p.starts_with("p/")).cloned().collect();
        let (a, b) = (pieces[0].clone(), pieces[1].clone());
        let piece_b = swapped[&b].clone();
        swapped.insert(a, piece_b);
        assert!(matches!(open(&swapped, PLACE, &sealing), Err(Error::Sealed(_))));

        let mut missing = objects.clone();
        missing.remove(&pieces[0]);
        assert!(matches!(open(&missing, PLACE, &sealing), Err(Error::Missing(_))));
    }

    #[test]
    fn a_newer_format_says_so() {
        let sealing = sealing();
        let json = serde_json::to_vec(&serde_json::json!({ "format": FORMAT + 1, "whatever": [] }))
            .unwrap();
        let manifest = sealing.seal_document(Kind::Manifest, PLACE, &compress(&json));
        let err = unpack(&manifest, &sealing, PLACE, |_| None).unwrap_err();
        assert!(matches!(err, Error::Format(n) if n == FORMAT + 1));
    }

    #[test]
    fn the_host_sees_no_content_and_no_plain_hashes() {
        let files = files();
        let packed = pack(&files, &sealing(), PLACE, |_| false);
        for object in &packed.objects {
            let bytes = object.bytes.as_ref().unwrap();
            assert!(!bytes.windows(12).any(|w| w == b"of a session"), "{}", object.path);
        }
        assert!(!packed.manifest.windows(13).any(|w| w == b"session.jsonl"));
    }
}
