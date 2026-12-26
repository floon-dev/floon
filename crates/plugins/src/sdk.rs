//! What a plugin in TypeScript imports as `floon`, and what an editor needs
//! to know of it.

use std::{
    io,
    path::{Path, PathBuf},
};

use serde_json::json;

use crate::{Folders, fetch};

/// The module's files, by name.
const FILES: [(&str, &str); 3] = [
    ("package.json", include_str!("../sdk/floon/package.json")),
    ("index.ts", include_str!("../sdk/floon/index.ts")),
    ("protocol.ts", include_str!("../sdk/floon/protocol.ts")),
];

/// The folder in a plugin's for what floon writes there. Git ignores it.
pub(crate) const FLOONS: &str = ".floon";

/// Writes the module, and gives the folder that programs find it in.
pub(crate) fn write(folders: &Folders) -> io::Result<PathBuf> {
    let sdk = folders.sdk();
    for (name, text) in FILES {
        write_if_other(&sdk.join(meta::APP_NAME).join(name), text)?;
    }
    Ok(sdk)
}

/// Writes the settings of TypeScript that a plugin's `tsconfig.json`
/// extends, so that editors and `floon plugin check` know what plugins
/// import, wherever floon keeps it.
pub(crate) fn set_up_editor(folders: &Folders, plugin: &Path) -> io::Result<PathBuf> {
    let modules = fetch::checker_folder(&folders.tools());
    let settings = json!({
        "compilerOptions": {
            "target": "esnext",
            "lib": ["esnext", "dom"],
            "module": "preserve",
            "moduleResolution": "bundler",
            "allowImportingTsExtensions": true,
            "resolveJsonModule": true,
            "strict": true,
            "noUncheckedIndexedAccess": true,
            "skipLibCheck": true,
            "noEmit": true,
            "types": ["bun-types"],
            "typeRoots": [modules],
            "paths": { "floon": [folders.sdk().join(meta::APP_NAME).join("index.ts")] },
        },
        "include": ["../**/*.ts"],
        "exclude": ["../node_modules"],
    });
    let folder = plugin.join(FLOONS);
    let path = folder.join("tsconfig.json");
    write_if_other(&folder.join(".gitignore"), "*\n")?;
    write_if_other(&path, &serde_json::to_string_pretty(&settings)?)?;
    Ok(path)
}

fn write_if_other(path: &Path, text: &str) -> io::Result<()> {
    if std::fs::read(path).is_ok_and(|there| there == text.as_bytes()) {
        return Ok(());
    }
    store::write_atomic(path, text.as_bytes())
}
