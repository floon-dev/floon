//! What runs and checks plugins, fetched once from npm's registry in fixed
//! versions: Bun, which floon does not bring along as it is larger than
//! floon, and for those who make plugins, TypeScript.

use std::{
    io::{self, Read},
    path::{Component, Path, PathBuf},
    time::Duration,
};

use base64::{Engine as _, prelude::BASE64_STANDARD};
use sha2::{Digest, Sha512};

const REGISTRY: &str = "https://registry.npmjs.org";
/// No package is larger, packed or not.
const MOST_BYTES: u64 = 400 * 1024 * 1024;

pub(crate) const BUN: &str = "1.5.0";

/// A package in one version, by its checksum.
struct Package {
    name: &'static str,
    version: &'static str,
    sha512: &'static str,
}

const fn package(name: &'static str, version: &'static str, sha512: &'static str) -> Package {
    Package { name, version, sha512 }
}

/// TypeScript, and the types of what Bun offers. In plain JavaScript, so
/// the same for every computer.
const CHECKER: [Package; 4] = [
    package(
        "typescript",
        "6.0.3",
        "y2TvuxSZPDyQakkFRPZHKFm+KKVqIisdg9/CZwm9ftvKXLP8NRWj38/ODjNbr43SsoXqNuAisEf1GdCxqWcdBw==",
    ),
    package(
        "bun-types",
        "1.5.0",
        "HRxf3tNMrtEtkN0nxmBQYyMGxXufB67mFDxuDqxjvBsPsl7w1sdegPZbB7m8I57YhK+wMCNQt3yaKI4NFATr6w==",
    ),
    package(
        "@types/node",
        "26.6.12",
        "h66s0eBOU3ft10iH445vz5xkINr7pxStqYUwrKDsTPlSFX8cpr95NvPL7//EXRZSWHAS5lhQMp+sRWO5a3teXg==",
    ),
    package(
        "undici-types",
        "8.9.0",
        "KTDyRTYX8sWmKXAikPHHSyc63CRPETMctyjKFupcC6OBLXT3xsN0e9aF7m+mIXutFWpUXuedtowG7iLOzp0kQg==",
    ),
];

/// Bun for this computer, if it is made for it.
fn bun_package() -> Option<Package> {
    let (name, sha512) = if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        if has_avx2() {
            (
                "@oven/bun-linux-x64",
                "D42dKQKqEJGGJ7ECSHkF8BV2M/nTP6ZJPr1p1ph3LHo79R4WPicLRDewd9O7yLRnExExNmr033YebWE8INHAPg==",
            )
        } else {
            (
                "@oven/bun-linux-x64-baseline",
                "IqKaO8sYyULHJnqfkC7fd8UxtUD92W08UjbQXDmode8b1vu3KOL0FKo3NitCi74Nua1+RESMdBBIyc1fPATCvA==",
            )
        }
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        (
            "@oven/bun-linux-aarch64",
            "2wuCl4uzDRyEcce91YcO/znzgCJPHNQ4tWp8tA24hreFW0jVlOwochNZ4ikPQ7rLFuh13ZpnWj766m3JcrVYhQ==",
        )
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        (
            "@oven/bun-darwin-aarch64",
            "4TxAYZCfVYcbjWLSCJQHnSHy6MO+XcVeyntguKYiUZfuYsQAVb3M0urLb4e6GkUosL6r3hfbZUwvjKTiG3uNNQ==",
        )
    } else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
        (
            "@oven/bun-darwin-x64",
            "89GflEv5byPV6J6z+Zxu0l6HOxoNp69bY1gDezNp9Cxjb1Oy+ZHf8+9XrOfEdPxgAItKGsQBzaJTGtHdFYEJRg==",
        )
    } else {
        return None;
    };
    Some(package(name, BUN, sha512))
}

/// Whether the processor has what Bun's usual build needs.
fn has_avx2() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        std::arch::is_x86_feature_detected!("avx2")
    }
    #[cfg(not(target_arch = "x86_64"))]
    false
}

/// Where Bun is or will be in `tools`.
fn bun_folder(tools: &Path) -> PathBuf {
    tools.join(format!("bun-{BUN}"))
}

fn program_in(folder: &Path) -> PathBuf {
    folder.join("bin/bun")
}

pub(crate) fn has_bun(tools: &Path) -> bool {
    program_in(&bun_folder(tools)).is_file()
}

/// Bun's program in `tools`, fetched if it is not there yet. Blocks.
pub(crate) fn bun(tools: &Path) -> io::Result<PathBuf> {
    let folder = bun_folder(tools);
    let program = program_in(&folder);
    if !has_bun(tools) {
        let package = bun_package()
            .ok_or_else(|| io::Error::other("Bun is not made for this kind of computer"))?;
        install(&folder, &[package], |_| String::new())?;
    }
    Ok(program)
}

/// The folder in `tools` with TypeScript and Bun's types as `node_modules`
/// has them, fetched if it is not there yet. Blocks.
pub(crate) fn checker(tools: &Path) -> io::Result<PathBuf> {
    let folder = checker_folder(tools);
    if !folder.is_dir() {
        install(&folder, &CHECKER, |package| package.name.to_owned())?;
    }
    Ok(folder)
}

/// Where [`checker`] is or will be.
pub(crate) fn checker_folder(tools: &Path) -> PathBuf {
    tools.join(format!("typescript-{}-bun-{BUN}", CHECKER[0].version)).join("node_modules")
}

/// Fetches `packages` and unpacks each in `place` of it in `folder`, which
/// is there whole or not at all.
fn install(
    folder: &Path,
    packages: &[Package],
    place: impl Fn(&Package) -> String,
) -> io::Result<()> {
    let parent = folder.parent().unwrap_or(folder);
    std::fs::create_dir_all(parent)?;
    let unpacked = tempfile::tempdir_in(parent)?;
    for package in packages {
        tracing::info!(name = package.name, version = package.version, "fetching for plugins");
        unpack(&download(package)?, &unpacked.path().join(place(package)))?;
    }
    match std::fs::rename(unpacked.path(), folder) {
        // Another floon, such as `floon plugin check`, was quicker.
        Err(_) if folder.is_dir() => Ok(()),
        renamed => renamed,
    }
}

fn download(package: &Package) -> io::Result<Vec<u8>> {
    let Package { name, version, .. } = package;
    let file = name.rsplit('/').next().unwrap_or(name);
    let url = format!("{REGISTRY}/{name}/-/{file}-{version}.tgz");
    let failed = |err: ureq::Error| io::Error::other(format!("{name} could not be fetched: {err}"));
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        // Bun is large, and some connections are slow.
        .timeout_global(Some(Duration::from_secs(20 * 60)))
        .user_agent(format!("{}/{}", meta::APP_NAME, meta::VERSION))
        .build()
        .into();
    let mut response = agent.get(&url).call().map_err(failed)?;
    let body = response.body_mut().with_config().limit(MOST_BYTES).read_to_vec().map_err(failed)?;
    if BASE64_STANDARD.encode(Sha512::digest(&body)) != package.sha512 {
        return Err(io::Error::other(format!("{name} is not what it should be: wrong checksum")));
    }
    Ok(body)
}

/// Unpacks an npm package, whose files are all in one folder, to `into`.
fn unpack(archive: &[u8], into: &Path) -> io::Result<()> {
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(archive).take(MOST_BYTES));
    for entry in archive.entries()? {
        let mut entry = entry?;
        let path: PathBuf = entry.path()?.components().skip(1).collect();
        let inside = path.components().all(|part| matches!(part, Component::Normal(_)));
        if path.as_os_str().is_empty() || !inside || !entry.header().entry_type().is_file() {
            continue;
        }
        let path = into.join(path);
        std::fs::create_dir_all(path.parent().unwrap_or(into))?;
        entry.unpack(&path)?;
    }
    Ok(())
}

#[test]
fn a_package_is_unpacked_without_its_outer_folder() {
    let mut archive = tar::Builder::new(Vec::new());
    for (path, text) in [("package/bin/tool", "run"), ("package/readme", "read")] {
        let mut header = tar::Header::new_gnu();
        header.set_size(text.len() as u64);
        header.set_mode(0o755);
        archive.append_data(&mut header, path, text.as_bytes()).unwrap();
    }
    let mut packed = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    io::Write::write_all(&mut packed, &archive.into_inner().unwrap()).unwrap();
    let folder = tempfile::tempdir().unwrap();
    unpack(&packed.finish().unwrap(), folder.path()).unwrap();
    assert_eq!(std::fs::read_to_string(folder.path().join("bin/tool")).unwrap(), "run");
    assert!(folder.path().join("readme").is_file());
}
