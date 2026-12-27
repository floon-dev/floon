//! What a plugin needs to be on the public list, beyond what it needs to
//! run: its page on the website, and links to that page, are made of it.

use std::{fs, io::Read, path::Path};

use protocol::PluginAbout;

use crate::manifest::IMAGE_BYTES;

/// The picture that links to a plugin's page show. A file beside the README
/// and no key of the manifest, which older versions would not understand.
const LINK_IMAGE: &str = "og-image.png";
/// Its size, or twice that.
const LINK_IMAGE_SIZE: (u32, u32) = (1200, 630);
const README: &str = "README.md";
/// The fewest characters that say something to a search engine.
const SHORTEST_DESCRIPTION: usize = 40;
const SHORTEST_README: usize = 300;

/// What the plugin in `folder` still needs to be listed, a line for each.
#[must_use]
pub fn missing(folder: &Path, about: &PluginAbout) -> Vec<String> {
    let mut missing = Vec::new();
    let mut need = |is_there: bool, what: &str| {
        if !is_there {
            missing.push(what.to_owned());
        }
    };
    need(about.author.is_some(), "`author`: who made it");
    need(about.license.is_some(), "`license`: what others may do with it, such as \"MIT\"");
    need(
        about.description.chars().count() >= SHORTEST_DESCRIPTION,
        &format!(
            "`description`: one sentence on what it does for the user, of {SHORTEST_DESCRIPTION} to 160 characters"
        ),
    );
    need(about.icon.is_some(), "`icon`: its symbol, an SVG or PNG");
    need(!about.images.is_empty(), "`images`: at least one picture of it at work in floon");
    let readme = fs::read_to_string(folder.join(README)).unwrap_or_default();
    need(
        readme.trim().chars().count() >= SHORTEST_README,
        &format!(
            "{README}: what it does and how to use it, in at least {SHORTEST_README} characters"
        ),
    );
    if let Err(why) = link_image(&folder.join(LINK_IMAGE)) {
        missing.push(format!("{LINK_IMAGE}: {why}"));
    }
    missing
}

/// Checks the picture for links in `file`.
fn link_image(file: &Path) -> Result<(), String> {
    let (width, height) = LINK_IMAGE_SIZE;
    // A link may lead out of the folder, and the website follows none.
    let Some(there) = fs::symlink_metadata(file).ok().filter(fs::Metadata::is_file) else {
        return Err(format!("the picture that links to its page show, {width} × {height}"));
    };
    if there.len() > IMAGE_BYTES {
        return Err(format!("larger than {} KB", IMAGE_BYTES / 1024));
    }
    match png_size(file) {
        None => Err("not a PNG".to_owned()),
        Some(size) if [(width, height), (2 * width, 2 * height)].contains(&size) => Ok(()),
        Some((is_wide, is_high)) => Err(format!(
            "{is_wide} × {is_high}, but it has to be {width} × {height}, or twice that"
        )),
    }
}

/// The size a PNG says it has, in its first bytes.
fn png_size(file: &Path) -> Option<(u32, u32)> {
    let mut start = [0; 24];
    fs::File::open(file).ok()?.read_exact(&mut start).ok()?;
    let start = start.strip_prefix(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR")?;
    let (width, height) = start.split_first_chunk()?;
    Some((u32::from_be_bytes(*width), u32::from_be_bytes(*height.first_chunk()?)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(width: u32, height: u32) -> Vec<u8> {
        let start = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";
        [&start[..], &width.to_be_bytes(), &height.to_be_bytes(), b"more"].concat()
    }

    #[test]
    fn all_that_a_page_is_made_of_is_asked_for() {
        let folder = tempfile::tempdir().unwrap();
        let mut about = PluginAbout { description: "Short".into(), ..PluginAbout::default() };
        let said = missing(folder.path(), &about).join("\n");
        let all =
            ["`author`", "`license`", "`description`", "`icon`", "`images`", README, LINK_IMAGE];
        for what in all {
            assert!(said.contains(what), "{what} in {said}");
        }
        assert_eq!(said.lines().count(), all.len(), "{said}");

        about.author = Some("Ada".into());
        about.license = Some("MIT".into());
        about.description = "Tells you when a check fails, and why it did".into();
        about.icon = Some("icon.svg".into());
        about.images = vec!["one.png".into()];
        fs::write(folder.path().join(README), "It tells you. ".repeat(30)).unwrap();
        fs::write(folder.path().join(LINK_IMAGE), png(1200, 630)).unwrap();
        assert_eq!(missing(folder.path(), &about), Vec::<String>::new());
    }

    #[test]
    fn the_picture_for_links_has_the_size_they_show() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join(LINK_IMAGE);
        for (picture, wrong) in [
            (png(1200, 630), None),
            (png(2400, 1260), None),
            (png(1600, 900), Some("1600 × 900")),
            (b"\xff\xd8\xff a photo, by its first bytes".to_vec(), Some("not a PNG")),
            (b"\x89PNG".to_vec(), Some("not a PNG")),
        ] {
            fs::write(&file, picture).unwrap();
            let said = link_image(&file);
            assert_eq!(said.is_ok(), wrong.is_none(), "{said:?}");
            assert!(wrong.is_none_or(|wrong| said.unwrap_err().contains(wrong)));
        }
        fs::remove_file(&file).unwrap();
        std::os::unix::fs::symlink("/etc/hostname", &file).unwrap();
        assert!(link_image(&file).is_err());
    }
}
