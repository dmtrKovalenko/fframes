//! Things that take seconds to compute and never change are kept in the temporary folder.

use std::{fs, path::PathBuf};

/// A number for the code that the data depends on. A change of it computes the data again.
fn version(sources: &[&str]) -> u64 {
    sources
        .iter()
        .flat_map(|s| s.bytes())
        .fold(0xcbf2_9ce4_8422_2325, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
        })
}

fn read(path: &PathBuf, version: u64, len: usize) -> Option<Vec<f32>> {
    let bytes = fs::read(path).ok()?;
    let (head, body) = bytes.split_at_checked(8)?;
    if head != version.to_le_bytes() || body.len() != len * 4 {
        return None;
    }
    Some(
        body.as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b))
            .collect(),
    )
}

/// `make` returns `len` numbers. They are read from disk when the same `sources` wrote them.
pub fn stored(
    name: &str,
    sources: &[&str],
    len: usize,
    make: impl FnOnce() -> Vec<f32>,
) -> Vec<f32> {
    let version = version(sources);
    let folder = std::env::temp_dir().join("fframes-fix-the-moon");
    let path = folder.join(name);
    if let Some(data) = read(&path, version, len) {
        return data;
    }
    let data = make();
    debug_assert_eq!(data.len(), len);
    let mut bytes = version.to_le_bytes().to_vec();
    bytes.extend(data.iter().flat_map(|v| v.to_le_bytes()));
    // Written under another name first, a second process never reads half a file. Without
    // a writable folder the film still renders, it only starts slower.
    let draft = folder.join(format!("{name}.{}", std::process::id()));
    if fs::create_dir_all(&folder).is_ok() && fs::write(&draft, bytes).is_ok() {
        let _ = fs::rename(&draft, &path);
    }
    data
}
