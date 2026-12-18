//! Size-limited log file with numbered older parts.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

/// `<name>`, `<name>.1`, `<name>.2`, ... up to a fixed number of files.
#[derive(Debug)]
pub struct RotatingFile {
    path: PathBuf,
    max_bytes: u64,
    files: usize,
    file: Option<File>,
    written: u64,
}

impl RotatingFile {
    /// Append to `path`, keeping at most `files` files of `max_bytes` each.
    /// I/O errors are not reported: a full disk must not stop the caller.
    #[must_use]
    pub fn open(path: PathBuf, max_bytes: u64, files: usize) -> Self {
        if let Some(dir) = path.parent() {
            let _ = fs::create_dir_all(dir);
        }
        let mut this = Self {
            path,
            max_bytes,
            files: files.max(1),
            file: None,
            written: 0,
        };
        this.reopen();
        this
    }

    /// Path of the file being written.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    fn part(&self, number: usize) -> PathBuf {
        if number == 0 {
            return self.path.clone();
        }
        let mut name = self.path.clone().into_os_string();
        name.push(format!(".{number}"));
        PathBuf::from(name)
    }

    fn reopen(&mut self) {
        let mut options = OpenOptions::new();
        options.create(true).append(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let file = options.open(&self.path).ok();
        // `mode` applies only on create; a file left by an older build keeps
        // its old bits otherwise.
        #[cfg(unix)]
        if let Some(f) = file.as_ref() {
            use std::os::unix::fs::PermissionsExt;
            let _ = f.set_permissions(fs::Permissions::from_mode(0o600));
        }
        self.written = file
            .as_ref()
            .and_then(|f| f.metadata().ok())
            .map_or(0, |m| m.len());
        self.file = file;
    }

    fn rotate(&mut self) {
        // Windows cannot rename a file that is still open.
        self.file = None;
        let _ = fs::remove_file(self.part(self.files - 1));
        for number in (1..self.files).rev() {
            let _ = fs::rename(self.part(number - 1), self.part(number));
        }
        self.reopen();
    }

    /// Append `line`, which carries its own line break.
    pub fn write_line(&mut self, line: &str) {
        let len = u64::try_from(line.len()).unwrap_or(u64::MAX);
        if self.written > 0 && self.written.saturating_add(len) > self.max_bytes {
            self.rotate();
        }
        if self.file.is_none() {
            self.reopen();
        }
        if let Some(file) = self.file.as_mut()
            && file.write_all(line.as_bytes()).is_ok()
        {
            let _ = file.flush();
            self.written = self.written.saturating_add(len);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::RotatingFile;
    use std::fs;

    #[test]
    fn keeps_three_files_and_drops_the_oldest() {
        let dir = std::env::temp_dir().join(format!("timbre_rotate_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("logs").join("app.log");
        let mut log = RotatingFile::open(path.clone(), 10, 3);
        for n in 0..5 {
            log.write_line(&format!("line-{n}\n"));
        }
        let read =
            |suffix: &str| fs::read_to_string(dir.join("logs").join(format!("app.log{suffix}")));
        assert_eq!(read("").expect("current"), "line-4\n");
        assert_eq!(read(".1").expect("first"), "line-3\n");
        assert_eq!(read(".2").expect("second"), "line-2\n");
        assert!(read(".3").is_err());
        assert_eq!(log.path(), path);
        drop(log);

        let mut reopened = RotatingFile::open(path, 100, 3);
        reopened.write_line("more\n");
        assert_eq!(read("").expect("appended"), "line-4\nmore\n");
        let _ = fs::remove_dir_all(&dir);
    }
}
