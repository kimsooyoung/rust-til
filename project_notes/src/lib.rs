//! Append a wrapped local-time marker to a text file.
//!
//! The single public function, [`append_timestamp`], opens the target file
//! in append mode (creating it if missing) and writes `<--YYYY-MM-DD HH:MM:SS-->`
//! followed by a blank line. Useful as a tiny "now" marker in a running notes
//! file.

use std::fs::OpenOptions;
use std::io::Write;
use std::path::Path;

use anyhow::{Context, Result};
use chrono::Local;

/// Append a timestamp marker to `filename`, creating the file if necessary.
pub fn append_timestamp(filename: &Path) -> Result<()> {
    let now = Local::now().format("%Y-%m-%d %H:%M:%S");
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(filename)
        .with_context(|| format!("opening {} for append", filename.display()))?;
    writeln!(file, "<--{now}-->\n")
        .with_context(|| format!("writing timestamp to {}", filename.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// Unique scratch path per test, removed on drop so reruns start clean.
    struct TempPath(std::path::PathBuf);

    impl TempPath {
        fn new(tag: &str) -> Self {
            let path = std::env::temp_dir().join(format!("project_notes_{tag}.txt"));
            let _ = fs::remove_file(&path);
            Self(path)
        }
    }

    impl Drop for TempPath {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.0);
        }
    }

    #[test]
    fn creates_file_when_missing() {
        let temp = TempPath::new("creates_file_when_missing");
        assert!(!temp.0.exists());
        append_timestamp(&temp.0).unwrap();
        assert!(temp.0.exists());
    }

    #[test]
    fn second_call_appends() {
        let temp = TempPath::new("second_call_appends");
        append_timestamp(&temp.0).unwrap();
        let after_first = fs::read_to_string(&temp.0).unwrap();
        append_timestamp(&temp.0).unwrap();
        let after_second = fs::read_to_string(&temp.0).unwrap();
        assert!(after_second.starts_with(&after_first));
        assert_eq!(after_second.len(), after_first.len() * 2);
    }

    #[test]
    fn content_matches_marker_shape() {
        let temp = TempPath::new("content_matches_marker_shape");
        append_timestamp(&temp.0).unwrap();
        let contents = fs::read_to_string(&temp.0).unwrap();
        // "<--YYYY-MM-DD HH:MM:SS-->\n\n"
        let marker = contents.strip_suffix("-->\n\n").expect("marker suffix");
        let stamp = marker.strip_prefix("<--").expect("marker prefix");
        assert!(
            chrono::NaiveDateTime::parse_from_str(stamp, "%Y-%m-%d %H:%M:%S").is_ok(),
            "unexpected timestamp body: {stamp:?}"
        );
    }
}
