//! Pure archive tree construction from a flat entry list.
//!
//! This module provides the data types and tree-building logic for ZIP archive
//! browsing. All logic is pure and side-effect-free so it can be property-tested
//! independently of I/O.

use serde::Serialize;
use std::io::Read;
use thiserror::Error;

/// Default cap on the decompressed size of one previewed entry (256 MiB).
pub const DEFAULT_MAX_EXTRACT_BYTES: u64 = 256 * 1024 * 1024;
/// Default cap on the compression ratio of one previewed entry.
pub const DEFAULT_MAX_EXTRACT_RATIO: u64 = 200;
/// The ratio check only applies to entries at least this large, so tiny but
/// highly compressible files (e.g. a short run of zeros) are not rejected.
pub const RATIO_CHECK_MIN_BYTES: u64 = 1024 * 1024;

/// Limits applied when extracting a single archive entry for preview.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExtractLimits {
    /// Max decompressed bytes. 0 = unlimited.
    pub max_bytes: u64,
    /// Max uncompressed/compressed ratio. 0 = unlimited.
    pub max_ratio: u64,
}

impl Default for ExtractLimits {
    fn default() -> Self {
        Self {
            max_bytes: DEFAULT_MAX_EXTRACT_BYTES,
            max_ratio: DEFAULT_MAX_EXTRACT_RATIO,
        }
    }
}

impl ExtractLimits {
    /// Read `ISOLATE_MAX_EXTRACT_BYTES` / `ISOLATE_MAX_EXTRACT_RATIO`, set by the
    /// launcher from the host config. Missing or unparsable values use defaults.
    pub fn from_env() -> Self {
        let get = |k: &str, d: u64| {
            std::env::var(k)
                .ok()
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(d)
        };
        Self {
            max_bytes: get("ISOLATE_MAX_EXTRACT_BYTES", DEFAULT_MAX_EXTRACT_BYTES),
            max_ratio: get("ISOLATE_MAX_EXTRACT_RATIO", DEFAULT_MAX_EXTRACT_RATIO),
        }
    }
}

/// Why an archive entry cannot be previewed.
#[derive(Error, Debug, Clone, PartialEq, Eq)]
pub enum ExtractError {
    #[error("Entry too large to preview ({size} bytes; limit {max} bytes)")]
    TooLarge { size: u64, max: u64 },

    #[error("Entry has a suspicious compression ratio ({ratio}:1; limit {max}:1)")]
    RatioTooHigh { ratio: u64, max: u64 },

    #[error("Failed to read entry content: {0}")]
    Io(String),
}

/// Check an entry's declared sizes before reading it.
pub fn check_entry(
    declared_size: u64,
    compressed_size: u64,
    limits: &ExtractLimits,
) -> Result<(), ExtractError> {
    if limits.max_bytes > 0 && declared_size > limits.max_bytes {
        return Err(ExtractError::TooLarge {
            size: declared_size,
            max: limits.max_bytes,
        });
    }
    if limits.max_ratio > 0 && declared_size >= RATIO_CHECK_MIN_BYTES {
        let ratio = declared_size / compressed_size.max(1);
        if ratio > limits.max_ratio {
            return Err(ExtractError::RatioTooHigh {
                ratio,
                max: limits.max_ratio,
            });
        }
    }
    Ok(())
}

/// Read an entry fully, never producing more than `limits.max_bytes`.
///
/// Declared sizes in an archive can lie, so the byte cap is enforced on the
/// actual stream. The initial allocation is also bounded by the cap.
pub fn read_entry_capped<R: Read>(
    reader: R,
    declared_size: u64,
    limits: &ExtractLimits,
) -> Result<Vec<u8>, ExtractError> {
    let mut buf = Vec::new();
    if limits.max_bytes == 0 {
        let mut reader = reader;
        reader
            .read_to_end(&mut buf)
            .map_err(|e| ExtractError::Io(e.to_string()))?;
        return Ok(buf);
    }
    buf.reserve(declared_size.min(limits.max_bytes) as usize);
    reader
        .take(limits.max_bytes + 1)
        .read_to_end(&mut buf)
        .map_err(|e| ExtractError::Io(e.to_string()))?;
    if buf.len() as u64 > limits.max_bytes {
        return Err(ExtractError::TooLarge {
            size: buf.len() as u64,
            max: limits.max_bytes,
        });
    }
    Ok(buf)
}

/// A single entry in a ZIP archive (file or directory).
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ArchiveEntry {
    /// Index of this entry within the archive (used for extraction).
    pub index: usize,
    /// Normalized path with forward slashes.
    pub path: String,
    /// Leaf name (last path component).
    pub name: String,
    /// Uncompressed size in bytes.
    pub size: u64,
    /// Whether this entry represents a directory.
    pub is_dir: bool,
}

/// A node in the hierarchical archive tree.
///
/// Directory nodes that were not explicitly present in the entry list are
/// "synthetic" — their `entry` field is `None`.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ArchiveNode {
    /// Display name (leaf component for this level).
    pub name: String,
    /// The archive entry at this node, or `None` for synthetic directories.
    pub entry: Option<ArchiveEntry>,
    /// Child nodes (subdirectories and files).
    pub children: Vec<ArchiveNode>,
}

/// Build a hierarchical tree from a flat, fully-enumerated entry list.
///
/// The returned root node represents the archive itself (name is empty string).
/// Each entry is placed at the correct depth by splitting its path on `/`.
/// Intermediate directories that are not explicitly listed as entries are
/// created as synthetic nodes (`entry: None`).
pub fn build_tree(entries: &[ArchiveEntry]) -> ArchiveNode {
    let mut root = ArchiveNode {
        name: String::new(),
        entry: None,
        children: Vec::new(),
    };

    for entry in entries {
        let parts: Vec<&str> = entry
            .path
            .split('/')
            .filter(|s| !s.is_empty())
            .collect();

        if parts.is_empty() {
            continue;
        }

        insert_entry(&mut root, &parts, entry);
    }

    // Sort children recursively for deterministic output
    sort_tree(&mut root);

    root
}

/// Recursively insert an entry into the tree at the path given by `parts`.
fn insert_entry(node: &mut ArchiveNode, parts: &[&str], entry: &ArchiveEntry) {
    if parts.is_empty() {
        return;
    }

    let segment = parts[0];
    let remaining = &parts[1..];

    // Find or create the child node for this segment
    let child_pos = node.children.iter().position(|c| c.name == segment);

    let child_idx = match child_pos {
        Some(idx) => idx,
        None => {
            // Create a new node for this segment
            let new_node = ArchiveNode {
                name: segment.to_string(),
                entry: None,
                children: Vec::new(),
            };
            node.children.push(new_node);
            node.children.len() - 1
        }
    };

    if remaining.is_empty() {
        // This is the final segment — attach the entry
        node.children[child_idx].entry = Some(entry.clone());
    } else {
        // Recurse into the child
        insert_entry(&mut node.children[child_idx], remaining, entry);
    }
}

/// Sort children of each node: directories first, then by name.
fn sort_tree(node: &mut ArchiveNode) {
    node.children.sort_by(|a, b| {
        let a_is_dir = a.entry.as_ref().map_or(true, |e| e.is_dir);
        let b_is_dir = b.entry.as_ref().map_or(true, |e| e.is_dir);
        // Directories first, then alphabetical
        b_is_dir.cmp(&a_is_dir).then_with(|| a.name.cmp(&b.name))
    });
    for child in &mut node.children {
        sort_tree(child);
    }
}

/// Find a node by following path segments from the root.
/// Useful for testing and navigation.
pub fn find_node<'a>(root: &'a ArchiveNode, path: &[&str]) -> Option<&'a ArchiveNode> {
    let mut current = root;
    for segment in path {
        match current.children.iter().find(|c| c.name == *segment) {
            Some(child) => current = child,
            None => return None,
        }
    }
    Some(current)
}

#[cfg(test)]
mod extract_limit_tests {
    use super::*;
    use std::io::Cursor;

    const MIB: u64 = 1024 * 1024;

    fn limits(max_mib: u64, ratio: u64) -> ExtractLimits {
        ExtractLimits { max_bytes: max_mib * MIB, max_ratio: ratio }
    }

    #[test]
    fn small_entry_passes() {
        assert_eq!(check_entry(1000, 500, &limits(1, 200)), Ok(()));
    }

    #[test]
    fn oversized_entry_rejected() {
        assert!(matches!(
            check_entry(10 * MIB, 10 * MIB, &limits(5, 200)),
            Err(ExtractError::TooLarge { .. })
        ));
    }

    #[test]
    fn high_ratio_large_entry_rejected() {
        assert!(matches!(
            check_entry(100 * MIB, 1000, &limits(256, 200)),
            Err(ExtractError::RatioTooHigh { .. })
        ));
    }

    #[test]
    fn zero_compressed_size_does_not_divide_by_zero() {
        assert!(matches!(
            check_entry(10 * MIB, 0, &limits(256, 200)),
            Err(ExtractError::RatioTooHigh { .. })
        ));
    }

    #[test]
    fn tiny_compressible_entry_not_rejected_by_ratio() {
        assert_eq!(check_entry(100_000, 10, &limits(256, 200)), Ok(()));
    }

    #[test]
    fn zero_limits_mean_unlimited() {
        let l = ExtractLimits { max_bytes: 0, max_ratio: 0 };
        assert_eq!(check_entry(u64::MAX, 1, &l), Ok(()));
    }

    #[test]
    fn capped_read_returns_data_within_limit() {
        let data = vec![7u8; 1000];
        let out = read_entry_capped(Cursor::new(data.clone()), 1000, &limits(1, 200)).unwrap();
        assert_eq!(out, data);
    }

    #[test]
    fn capped_read_stops_when_declared_size_lies() {
        // Declared 10 bytes, actually 3 MiB: the stream cap must catch it.
        let data = vec![0u8; (3 * MIB) as usize];
        let err = read_entry_capped(Cursor::new(data), 10, &limits(2, 200)).unwrap_err();
        assert!(matches!(err, ExtractError::TooLarge { .. }));
    }

    #[test]
    fn capped_read_does_not_preallocate_declared_size() {
        // A forged declared size of u64::MAX must not trigger a huge allocation.
        let out = read_entry_capped(Cursor::new(vec![1u8; 4]), u64::MAX, &limits(1, 200)).unwrap();
        assert_eq!(out.len(), 4);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_file_entry(index: usize, path: &str, size: u64) -> ArchiveEntry {
        let name = path
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or(path)
            .to_string();
        ArchiveEntry {
            index,
            path: path.to_string(),
            name,
            size,
            is_dir: false,
        }
    }

    fn make_dir_entry(index: usize, path: &str) -> ArchiveEntry {
        let name = path
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or(path)
            .to_string();
        ArchiveEntry {
            index,
            path: path.to_string(),
            name,
            size: 0,
            is_dir: true,
        }
    }

    #[test]
    fn empty_entries_produces_empty_root() {
        let tree = build_tree(&[]);
        assert_eq!(tree.name, "");
        assert!(tree.children.is_empty());
        assert!(tree.entry.is_none());
    }

    #[test]
    fn single_file_at_root() {
        let entries = vec![make_file_entry(0, "hello.txt", 42)];
        let tree = build_tree(&entries);

        assert_eq!(tree.children.len(), 1);
        let child = &tree.children[0];
        assert_eq!(child.name, "hello.txt");
        assert!(child.entry.is_some());
        let e = child.entry.as_ref().unwrap();
        assert_eq!(e.size, 42);
        assert_eq!(e.index, 0);
        assert!(!e.is_dir);
    }

    #[test]
    fn nested_directory_structure() {
        let entries = vec![
            make_dir_entry(0, "src/"),
            make_file_entry(1, "src/main.rs", 1024),
            make_file_entry(2, "src/lib.rs", 512),
            make_file_entry(3, "Cargo.toml", 256),
        ];
        let tree = build_tree(&entries);

        // Root has two children: "src" dir and "Cargo.toml" file
        assert_eq!(tree.children.len(), 2);

        // src directory comes first (directories first)
        let src = &tree.children[0];
        assert_eq!(src.name, "src");
        assert!(src.entry.as_ref().unwrap().is_dir);

        // src has two file children
        assert_eq!(src.children.len(), 2);

        // Sorted alphabetically
        assert_eq!(src.children[0].name, "lib.rs");
        assert_eq!(src.children[0].entry.as_ref().unwrap().size, 512);
        assert_eq!(src.children[1].name, "main.rs");
        assert_eq!(src.children[1].entry.as_ref().unwrap().size, 1024);

        // Cargo.toml
        let cargo = &tree.children[1];
        assert_eq!(cargo.name, "Cargo.toml");
        assert_eq!(cargo.entry.as_ref().unwrap().size, 256);
    }

    #[test]
    fn synthetic_directories_created_when_not_explicit() {
        // Only file entries — no explicit directory entries
        let entries = vec![
            make_file_entry(0, "a/b/c.txt", 100),
            make_file_entry(1, "a/b/d.txt", 200),
            make_file_entry(2, "a/e.txt", 50),
        ];
        let tree = build_tree(&entries);

        // "a" should be a synthetic dir (no entry)
        let a = find_node(&tree, &["a"]).unwrap();
        assert!(a.entry.is_none()); // synthetic
        assert_eq!(a.children.len(), 2); // "b" dir and "e.txt" file

        // "a/b" should also be synthetic
        let b = find_node(&tree, &["a", "b"]).unwrap();
        assert!(b.entry.is_none()); // synthetic
        assert_eq!(b.children.len(), 2);

        // Files are placed correctly with metadata preserved
        let c = find_node(&tree, &["a", "b", "c.txt"]).unwrap();
        assert_eq!(c.entry.as_ref().unwrap().size, 100);
        assert_eq!(c.entry.as_ref().unwrap().index, 0);

        let d = find_node(&tree, &["a", "b", "d.txt"]).unwrap();
        assert_eq!(d.entry.as_ref().unwrap().size, 200);
        assert_eq!(d.entry.as_ref().unwrap().index, 1);
    }

    #[test]
    fn duplicate_path_prefixes_handled() {
        let entries = vec![
            make_file_entry(0, "lib/core/mod.rs", 100),
            make_file_entry(1, "lib/core/utils.rs", 200),
            make_file_entry(2, "lib/extra.rs", 50),
        ];
        let tree = build_tree(&entries);

        let lib = find_node(&tree, &["lib"]).unwrap();
        assert_eq!(lib.children.len(), 2); // "core" and "extra.rs"

        let core = find_node(&tree, &["lib", "core"]).unwrap();
        assert_eq!(core.children.len(), 2); // "mod.rs" and "utils.rs"
    }

    #[test]
    fn preserves_name_and_size() {
        let entries = vec![
            make_file_entry(0, "docs/readme.md", 9999),
            make_file_entry(1, "docs/license.txt", 1234),
        ];
        let tree = build_tree(&entries);

        let readme = find_node(&tree, &["docs", "readme.md"]).unwrap();
        let entry = readme.entry.as_ref().unwrap();
        assert_eq!(entry.name, "readme.md");
        assert_eq!(entry.size, 9999);

        let license = find_node(&tree, &["docs", "license.txt"]).unwrap();
        let entry = license.entry.as_ref().unwrap();
        assert_eq!(entry.name, "license.txt");
        assert_eq!(entry.size, 1234);
    }

    #[test]
    fn trailing_slash_in_dir_path_handled() {
        let entries = vec![
            make_dir_entry(0, "folder/"),
            make_file_entry(1, "folder/file.txt", 10),
        ];
        let tree = build_tree(&entries);

        let folder = find_node(&tree, &["folder"]).unwrap();
        assert!(folder.entry.as_ref().unwrap().is_dir);
        assert_eq!(folder.children.len(), 1);
        assert_eq!(folder.children[0].name, "file.txt");
    }
}
