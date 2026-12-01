//! Access to a procfs tree: the live `/proc`, or a fixture directory in tests.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// A procfs root. All paths are relative to it, for example `"stat"` or `"1234/stat"`.
#[derive(Debug, Clone)]
pub struct ProcFs {
    root: PathBuf,
}

impl ProcFs {
    pub fn live() -> Self {
        Self::at("/proc")
    }

    pub fn at(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Reads a file into `buf`, replacing its contents. Reusing `buf` avoids allocating
    /// for every read in steady state.
    pub fn read_into(&self, rel: &str, buf: &mut String) -> io::Result<()> {
        use std::io::Read;
        buf.clear();
        fs::File::open(self.root.join(rel))?.read_to_string(buf)?;
        Ok(())
    }

    pub fn read(&self, rel: &str) -> io::Result<String> {
        let mut s = String::new();
        self.read_into(rel, &mut s)?;
        Ok(s)
    }

    /// Lists the numeric (PID) directory entries. Entries that vanish mid-scan are skipped.
    pub fn pids(&self) -> io::Result<Vec<u32>> {
        let mut pids: Vec<u32> = fs::read_dir(&self.root)?
            .filter_map(Result::ok)
            .filter_map(|e| e.file_name().to_str()?.parse().ok())
            .collect();
        pids.sort_unstable();
        Ok(pids)
    }
}
