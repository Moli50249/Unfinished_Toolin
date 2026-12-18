//! Current-workspace file metadata, chunking, and conflict detection.

use cap_fs_ext::{DirExt, FollowSymlinks, OpenOptionsFollowExt, OpenOptionsSyncExt};
use cap_std::{
    ambient_authority,
    fs::{Dir, File, OpenOptions},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{io, io::Read, path::Path, time::UNIX_EPOCH};
use toolin_core::ErrorCode;
use toolin_protocol::MAX_FILE_BYTES;

const MAX_LIST_ENTRIES: usize = 4096;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileMeta {
    pub workspace_id: String,
    pub path: String,
    pub size: u64,
    pub mtime: u64,
    pub sha256: Option<String>,
    pub mode: FileMode,
    pub is_binary: Option<bool>,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileMode {
    Readonly,
    ReadwriteAllowed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entry {
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Page {
    pub entries: Vec<Entry>,
    pub next_offset: Option<usize>,
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Conflict {
    pub path: String,
    pub local_sha256: String,
    pub remote_sha256: String,
    pub base_sha256: String,
    pub action_required: &'static str,
}

pub fn detect_conflict(path: &str, current: &str, uploaded: &str, base: &str) -> Option<Conflict> {
    (current != base && current != uploaded).then(|| Conflict {
        path: path.into(),
        local_sha256: uploaded.into(),
        remote_sha256: current.into(),
        base_sha256: base.into(),
        action_required: "merge_manual",
    })
}

pub struct Workspace {
    id: String,
    root: Dir,
}

impl Workspace {
    pub fn open(id: String, root: &Path) -> Result<Self, ErrorCode> {
        let root = root.canonicalize().map_err(map_io)?;
        if root.parent().is_none() || !root.is_dir() {
            return Err(ErrorCode::WorkspaceOutOfBounds);
        }
        Ok(Self {
            id,
            root: Dir::open_ambient_dir(root, ambient_authority()).map_err(map_io)?,
        })
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn list(&self, relative: &str, offset: usize, limit: usize) -> Result<Page, ErrorCode> {
        if offset > MAX_LIST_ENTRIES || !(1..=100).contains(&limit) {
            return Err(ErrorCode::RateLimited);
        }
        let segments = validate(relative, true)?;
        let dir = self.directory(&segments)?;
        let mut entries = Vec::new();
        let mut truncated = false;
        for (index, item) in dir.entries().map_err(map_io)?.enumerate() {
            if index >= MAX_LIST_ENTRIES {
                truncated = true;
                break;
            }
            let Ok(item) = item else {
                continue;
            };
            let name = item.file_name();
            let Some(name) = name.to_str().filter(|part| safe_component(part)) else {
                continue;
            };
            let path = if relative.is_empty() {
                name.into()
            } else {
                format!("{relative}/{name}")
            };
            let Ok(meta) = dir.symlink_metadata(name) else {
                continue;
            };
            if !meta.is_dir() && !meta.is_file() {
                continue;
            }
            entries.push(Entry {
                path,
                is_dir: meta.is_dir(),
                size: meta.len(),
            });
        }
        entries.sort_unstable_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| a.path.cmp(&b.path)));
        let next_offset = (offset + limit < entries.len()).then_some(offset + limit);
        Ok(Page {
            entries: entries.into_iter().skip(offset).take(limit).collect(),
            next_offset,
            truncated,
        })
    }

    pub fn metadata(&self, path: &str) -> Result<FileMeta, ErrorCode> {
        let file = self.open_file(path)?;
        let meta = file.metadata().map_err(map_io)?;
        let modified = meta
            .modified()
            .ok()
            .and_then(|mtime| mtime.into_std().duration_since(UNIX_EPOCH).ok())
            .and_then(|duration| u64::try_from(duration.as_millis()).ok())
            .unwrap_or(0);
        let mut result = FileMeta {
            workspace_id: self.id.clone(),
            path: path.into(),
            size: meta.len(),
            mtime: modified,
            sha256: None,
            mode: FileMode::Readonly,
            is_binary: None,
        };
        if meta.len() <= MAX_FILE_BYTES {
            let contents = bounded_read(file)?;
            result.size = contents.len() as u64;
            result.sha256 = Some(sha256(&contents));
            result.is_binary =
                Some(contents.contains(&0) || std::str::from_utf8(&contents).is_err());
        }
        Ok(result)
    }

    pub fn read(&self, path: &str, expected_sha256: &str) -> Result<Vec<u8>, ErrorCode> {
        let file = self.open_file(path)?;
        if file.metadata().map_err(map_io)?.len() > MAX_FILE_BYTES {
            return Err(ErrorCode::FileTooLarge);
        }
        let contents = bounded_read(file)?;
        if sha256(&contents) != expected_sha256 {
            return Err(ErrorCode::FileConflict);
        }
        Ok(contents)
    }

    fn directory(&self, segments: &[&str]) -> Result<Dir, ErrorCode> {
        let mut dir = self.root.try_clone().map_err(map_io)?;
        for part in segments {
            dir = dir.open_dir_nofollow(part).map_err(map_io)?;
        }
        Ok(dir)
    }

    fn open_file(&self, path: &str) -> Result<File, ErrorCode> {
        let segments = validate(path, false)?;
        let (name, parent) = segments
            .split_last()
            .ok_or(ErrorCode::WorkspaceOutOfBounds)?;
        let dir = self.directory(parent)?;
        if !dir.symlink_metadata(name).map_err(map_io)?.is_file() {
            return Err(ErrorCode::WorkspaceOutOfBounds);
        }
        let mut options = OpenOptions::new();
        options.read(true).follow(FollowSymlinks::No).nonblock(true);
        let file = dir.open_with(name, &options).map_err(map_io)?;
        if !file.metadata().map_err(map_io)?.is_file() {
            return Err(ErrorCode::WorkspaceOutOfBounds);
        }
        Ok(file)
    }
}

pub fn sha256(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn bounded_read(file: File) -> Result<Vec<u8>, ErrorCode> {
    let mut bytes = Vec::new();
    file.take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(map_io)?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(ErrorCode::FileTooLarge);
    }
    Ok(bytes)
}

fn map_io(_: io::Error) -> ErrorCode {
    ErrorCode::WorkspaceOutOfBounds
}

fn validate(path: &str, root_allowed: bool) -> Result<Vec<&str>, ErrorCode> {
    if path.is_empty() && root_allowed {
        return Ok(Vec::new());
    }
    if path.len() > 1024 {
        return Err(ErrorCode::WorkspaceOutOfBounds);
    }
    let parts: Vec<_> = path.split('/').collect();
    if parts.len() > 64 || parts.iter().any(|part| !safe_component(part)) {
        return Err(ErrorCode::WorkspaceOutOfBounds);
    }
    Ok(parts)
}

fn safe_component(part: &str) -> bool {
    if part.is_empty()
        || part.len() > 255
        || part.starts_with('.')
        || part.ends_with([' ', '.'])
        || part
            .chars()
            .any(|c| c.is_control() || "\\/:*?\"<>|".contains(c))
    {
        return false;
    }
    let lower = part.to_ascii_lowercase();
    if ["target", "dist", "build", "node_modules", "__pycache__"].contains(&lower.as_str()) {
        return false;
    }
    let base = lower.split('.').next().unwrap_or_default();
    if ["con", "prn", "aux", "nul", "conin$", "conout$"].contains(&base)
        || ["com", "lpt"].iter().any(|prefix| {
            base.strip_prefix(prefix).is_some_and(|suffix| {
                matches!(
                    suffix,
                    "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                )
            })
        })
    {
        return false;
    }
    ![".pem", ".pfx", ".p12", ".key", ".keystore", ".jks"]
        .iter()
        .any(|ext| lower.ends_with(ext))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ambiguous_and_outside_paths_fail_before_access() {
        for path in [
            "../secret",
            "/root",
            "C:/a",
            "a\\b",
            "a//b",
            "a/./b",
            "info:stream",
            ".git/config",
            "CON.txt",
            "COM¹",
            "note. ",
            "cert.pem",
            "target/bin",
        ] {
            assert_eq!(
                validate(path, false),
                Err(ErrorCode::WorkspaceOutOfBounds),
                "{path}"
            );
        }
        assert_eq!(validate("src/main.rs", false), Ok(vec!["src", "main.rs"]));
    }

    #[test]
    fn reads_versioned_files_and_never_reads_oversized_content() {
        let temp = tempfile::tempdir().unwrap();
        std::fs::write(temp.path().join("readme.txt"), b"one").unwrap();
        std::fs::write(temp.path().join(".env"), b"ignore").unwrap();
        let file = std::fs::File::create(temp.path().join("large.bin")).unwrap();
        file.set_len(MAX_FILE_BYTES + 1).unwrap();
        let ws = Workspace::open("workspace".into(), temp.path()).unwrap();
        let page = ws.list("", 0, 1).unwrap();
        assert_eq!(page.entries[0].path, "large.bin");
        assert_eq!(page.next_offset, Some(1));
        assert!(ws.metadata("large.bin").unwrap().sha256.is_none());
        assert_eq!(ws.read("large.bin", "hash"), Err(ErrorCode::FileTooLarge));
        let hash = ws.metadata("readme.txt").unwrap().sha256.unwrap();
        assert_eq!(ws.read("readme.txt", &hash).unwrap(), b"one");
        std::fs::write(temp.path().join("readme.txt"), b"two").unwrap();
        assert_eq!(ws.read("readme.txt", &hash), Err(ErrorCode::FileConflict));
        assert!(detect_conflict("readme.txt", "two", "three", "one").is_some());
    }
}
