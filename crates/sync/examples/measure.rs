//! Measures the format on real session files: what the first sync
//! stores, how long packing and restoring take, whether the files come
//! back byte for byte, and what a sync after the last turn stores.
//!
//! ```text
//! cargo run --release -p sync --example measure -- <file>...
//! ```
//!
//! The last turn is taken to be the last 300 KB of the first file, at a
//! line end. `--pack-only` packs the files once and nothing else, to
//! measure what packing alone takes.

use std::{collections::HashMap, time::Instant};

use sync::{File, Packed, Sealing, SyncKey, pack, unpack};

const PLACE: &str = "refs/floon/me/measure/session/version";
const TURN: usize = 300 << 10;

fn main() {
    let mut paths: Vec<String> = std::env::args().skip(1).collect();
    let pack_only = paths.first().is_some_and(|arg| arg == "--pack-only");
    if pack_only {
        paths.remove(0);
    }
    assert!(!paths.is_empty(), "usage: measure [--pack-only] <file>...");
    let files: Vec<File> = paths
        .iter()
        .map(|path| File { path: path.clone(), bytes: std::fs::read(path).expect("readable") })
        .collect();
    let sealing = Sealing::private(&SyncKey::generate());
    let raw: usize = files.iter().map(|file| file.bytes.len()).sum();
    println!("files: {} ({})", files.len(), size(raw));
    if pack_only {
        let started = Instant::now();
        let packed = pack(&files, &sealing, PLACE, |_| false);
        report("pack", &packed, started.elapsed());
        return;
    }

    // The session before its last turn, then whole.
    let mut before = files.clone();
    let first = &mut before[0].bytes;
    let cut = first.len().saturating_sub(TURN);
    let cut = first[..cut].iter().rposition(|&b| b == b'\n').map_or(0, |at| at + 1);
    first.truncate(cut);

    let mut store = HashMap::new();
    let started = Instant::now();
    let packed = pack(&before, &sealing, PLACE, |_| false);
    let took = started.elapsed();
    keep(&packed, &mut store);
    report("first sync (before the last turn)", &packed, took);

    let started = Instant::now();
    let packed = pack(&files, &sealing, PLACE, |path| store.contains_key(path));
    let took = started.elapsed();
    keep(&packed, &mut store);
    report(
        &format!("sync after the last turn ({})", size(raw - before_size(&before, &files))),
        &packed,
        took,
    );

    let started = Instant::now();
    let restored = unpack(&packed.manifest, &sealing, PLACE, |path| store.get(path).cloned())
        .expect("restored");
    println!("restore: {:.0?}, byte for byte: {}", started.elapsed(), restored == files);
    let stored: usize = store.values().map(Vec::len).sum();
    println!("stored in all: {} in {} objects", size(stored), store.len());
}

fn before_size(before: &[File], files: &[File]) -> usize {
    files.iter().map(|f| f.bytes.len()).sum::<usize>()
        - (files[0].bytes.len() - before[0].bytes.len())
}

fn keep(packed: &Packed, store: &mut HashMap<String, Vec<u8>>) {
    for object in &packed.objects {
        if let Some(bytes) = &object.bytes {
            store.insert(object.path.clone(), bytes.clone());
        }
    }
}

fn report(what: &str, packed: &Packed, took: std::time::Duration) {
    let new: Vec<_> = packed.objects.iter().filter(|o| o.bytes.is_some()).collect();
    let images = packed.objects.iter().filter(|o| o.path.starts_with("i/")).count();
    let pieces = packed.objects.len() - images;
    println!(
        "{what}: {:.0?}; {pieces} pieces, {images} images; new: {} objects, {} (+ manifest {})",
        took,
        new.len(),
        size(packed.new_bytes()),
        size(packed.manifest.len()),
    );
}

#[expect(clippy::cast_precision_loss, reason = "sizes to read")]
fn size(bytes: usize) -> String {
    match bytes {
        b if b >= 1 << 20 => format!("{:.1} MB", b as f64 / f64::from(1 << 20)),
        b if b >= 1 << 10 => format!("{:.1} KB", b as f64 / f64::from(1 << 10)),
        b => format!("{b} B"),
    }
}
