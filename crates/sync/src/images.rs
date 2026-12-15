//! Images in a session's files: kept as base64 in its lines, often twice,
//! and most of a large session's size. They are taken out before the
//! file is cut into pieces, kept once as their bytes, and put back when
//! it is restored.
//!
//! Any agent's format works alike: an image is a run of base64 in a JSON
//! string (`"iVBOR…"`, or after `base64,` in a data URL) that decodes to
//! a PNG, JPEG, GIF or WebP, and whose bytes encode back to exactly the
//! same run. Anything else stays in the line.

use base64::{Engine as _, engine::general_purpose::STANDARD};

/// A shorter run is no image worth taking out.
const MIN_RUN: usize = 1024;

/// `file` without its images, and for each image taken out where its
/// base64 was in what is left, and what `keep` made of its bytes: they
/// are let go at once, so that a large session's images are never all
/// held at the same time.
pub(crate) fn take<T>(
    file: &[u8],
    mut keep: impl FnMut(Vec<u8>) -> T,
) -> (Vec<u8>, Vec<(usize, T)>) {
    let mut rest = Vec::new();
    let mut taken = Vec::new();
    let mut copied = 0;
    let mut at = 0;
    while at < file.len() {
        if !is_base64(file[at]) {
            at += 1;
            continue;
        }
        let start = at;
        while at < file.len() && is_base64(file[at]) {
            at += 1;
        }
        let mut end = at;
        while end < file.len() && end - at < 2 && file[end] == b'=' {
            end += 1;
        }
        let opened = start > 0 && matches!(file[start - 1], b'"' | b',');
        let closed = file.get(end) == Some(&b'"');
        if opened
            && closed
            && end - start >= MIN_RUN
            && (end - start) % 4 == 0
            && let Some(bytes) = image(&file[start..end])
        {
            rest.extend_from_slice(&file[copied..start]);
            taken.push((rest.len(), keep(bytes)));
            copied = end;
        }
        at = end.max(at);
    }
    rest.extend_from_slice(&file[copied..]);
    (rest, taken)
}

/// `rest` with the images taken out of it put back: each where its
/// base64 was, in order.
pub(crate) fn put_back(rest: &[u8], images: &[(usize, &[u8])]) -> Option<Vec<u8>> {
    let size = images.iter().map(|(_, bytes)| bytes.len().div_ceil(3) * 4).sum::<usize>();
    let mut file = Vec::with_capacity(rest.len() + size);
    let mut copied = 0;
    for &(at, bytes) in images {
        file.extend_from_slice(rest.get(copied..at)?);
        file.extend_from_slice(STANDARD.encode(bytes).as_bytes());
        copied = at;
    }
    file.extend_from_slice(rest.get(copied..)?);
    Some(file)
}

/// The image `run` encodes, if it encodes one exactly.
fn image(run: &[u8]) -> Option<Vec<u8>> {
    let bytes = STANDARD.decode(run).ok()?;
    let known = bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        || bytes.starts_with(&[0xff, 0xd8, 0xff])
        || bytes.starts_with(b"GIF8")
        || (bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP"));
    // Base64 with other padding or stray bits decodes too, but would not
    // come back the same.
    (known && STANDARD.encode(&bytes).as_bytes() == run).then_some(bytes)
}

fn is_base64(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'+' || byte == b'/'
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A PNG of `size` bytes, its content from `seed`.
    pub(crate) fn png(size: usize, seed: u8) -> Vec<u8> {
        let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
        bytes.extend((0..size).map(|i| (i.to_le_bytes()[0]).wrapping_mul(31).wrapping_add(seed)));
        bytes
    }

    fn line(image: &[u8]) -> Vec<u8> {
        format!(
            "{{\"type\":\"image\",\"source\":{{\"data\":\"{}\"}},\"url\":\"data:image/png;base64,{}\"}}\n",
            STANDARD.encode(image),
            STANDARD.encode(image)
        )
        .into_bytes()
    }

    #[test]
    fn images_are_taken_out_and_put_back_exactly() {
        let image = png(5000, 1);
        let file = [b"{\"a\":1}\n".to_vec(), line(&image), line(&png(3001, 2))].concat();
        let (rest, taken) = take(&file, |bytes| bytes);
        assert_eq!(taken.len(), 4);
        assert_eq!(taken[0].1, image);
        assert!(rest.len() < 300, "{}", rest.len());
        assert_eq!(put_back(&rest, &borrowed(&taken)).unwrap(), file);
    }

    #[test]
    fn what_is_not_an_image_stays() {
        let text = STANDARD.encode(vec![b'a'; 3000]);
        let short = STANDARD.encode(png(100, 1));
        // Not in a string of its own.
        let inside = format!("x{}", STANDARD.encode(png(3000, 1)));
        for value in [text, short, inside] {
            let file = format!("{{\"data\":\"{value}\"}}\n").into_bytes();
            let (rest, taken) = take(&file, |bytes| bytes);
            assert_eq!(taken, Vec::new());
            assert_eq!(rest, file);
        }
    }

    #[test]
    fn base64_that_would_not_come_back_the_same_stays() {
        let mut run = STANDARD.encode(png(3001, 1)).into_bytes();
        // Stray bits in the last digit before the padding.
        let last = run.iter().rposition(|&b| b != b'=').unwrap();
        run[last] = if run[last] == b'A' { b'B' } else { b'A' };
        let file = [b"\"".as_slice(), &run, b"\"\n"].concat();
        let (rest, taken) = take(&file, |bytes| bytes);
        if taken.is_empty() {
            assert_eq!(rest, file);
        } else {
            // Decoded after all: it must come back the same.
            assert_eq!(put_back(&rest, &borrowed(&taken)).unwrap(), file);
        }
    }

    #[test]
    fn a_broken_position_is_refused() {
        assert!(put_back(b"abc", &[(9, png(10, 1).as_slice())]).is_none());
    }

    fn borrowed(taken: &[(usize, Vec<u8>)]) -> Vec<(usize, &[u8])> {
        taken.iter().map(|(at, bytes)| (*at, bytes.as_slice())).collect()
    }
}
