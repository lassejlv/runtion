//! The last copy of the workspace on disk, so the app opens on your pages at once and still
//! shows them offline. Only worker threads read and write it.

use std::path::PathBuf;

use crate::notion::{Doc, Item};

const APP_ID: &str = "dev.runtion";

fn dir() -> Option<PathBuf> {
    rune::dirs::AppDirs::new(APP_ID).map(|d| d.cache().to_path_buf())
}

/// A token's own folder, named by a hash of it, so two workspaces never mix.
fn workspace_dir(token: &str) -> Option<PathBuf> {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in token.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    Some(dir()?.join(format!("{h:016x}")))
}

fn write(path: PathBuf, bytes: Vec<u8>) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let tmp = path.with_extension("tmp");
    if std::fs::write(&tmp, bytes).is_ok() {
        let _ = std::fs::rename(&tmp, &path);
    }
}

pub fn load_items(token: &str) -> Option<(Vec<Item>, Option<String>)> {
    let bytes = std::fs::read(workspace_dir(token)?.join("workspace.json")).ok()?;
    serde_json::from_slice(&bytes).ok()
}

pub fn save_items(token: &str, items: &[Item], name: &Option<String>) {
    if let (Some(d), Ok(bytes)) = (workspace_dir(token), serde_json::to_vec(&(items, name))) {
        write(d.join("workspace.json"), bytes);
    }
}

fn doc_file(token: &str, id: &str) -> Option<PathBuf> {
    let safe: String = id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect();
    Some(
        workspace_dir(token)?
            .join("pages")
            .join(format!("{safe}.json")),
    )
}

pub fn load_doc(token: &str, id: &str) -> Option<Doc> {
    serde_json::from_slice(&std::fs::read(doc_file(token, id)?).ok()?).ok()
}

pub fn save_doc(token: &str, doc: &Doc) {
    if let (Some(p), Ok(bytes)) = (doc_file(token, &doc.id), serde_json::to_vec(doc)) {
        write(p, bytes);
    }
}

pub fn forget_doc(token: &str, id: &str) {
    if let Some(p) = doc_file(token, id) {
        let _ = std::fs::remove_file(p);
    }
}

/// An image's place on disk, named by its address without the query: Notion signs its files'
/// addresses afresh each hour, but the file behind one stays the same.
fn image_path(token: &str, url: &str) -> Option<PathBuf> {
    use sha2::{Digest, Sha256};
    let stable = url.split('?').next().unwrap_or(url);
    let hash = Sha256::digest(stable.as_bytes());
    let name: String = hash[..16].iter().map(|b| format!("{b:02x}")).collect();
    Some(workspace_dir(token)?.join("images").join(name))
}

/// The bytes of an image seen before, without asking the network.
pub fn load_image(token: &str, url: &str) -> Option<Vec<u8>> {
    std::fs::read(image_path(token, url)?).ok()
}

/// Keeps an image's bytes for next time; images over 16 MB aren't kept, and past 400 kept
/// images the 100 least recently written go.
pub fn save_image(token: &str, url: &str, bytes: &[u8]) {
    if bytes.len() > 16 * 1024 * 1024 {
        return;
    }
    let Some(path) = image_path(token, url) else {
        return;
    };
    if let Some(folder) = path.parent()
        && let Ok(list) = std::fs::read_dir(folder)
    {
        let mut kept: Vec<(std::time::SystemTime, PathBuf)> = list
            .flatten()
            .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
            .collect();
        if kept.len() >= 400 {
            kept.sort();
            for (_, old) in kept.into_iter().take(100) {
                let _ = std::fs::remove_file(old);
            }
        }
    }
    write(path, bytes.to_vec());
}

#[cfg(test)]
mod tests {
    use super::image_path;

    #[test]
    fn an_image_keeps_its_place_when_notion_signs_it_again() {
        let a = image_path("t", "https://files.notion/a/photo.png?X-Amz-Date=1");
        let b = image_path("t", "https://files.notion/a/photo.png?X-Amz-Date=2");
        let c = image_path("t", "https://files.notion/b/photo.png?X-Amz-Date=1");
        assert_eq!(a, b);
        assert_ne!(a, c);
    }
}
