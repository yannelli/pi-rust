//! Directories containing executable extension code must be private.

use std::io;
use std::path::Path;

pub(crate) fn private_dir(dir: &Path) -> io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let refuse = |why: String| io::Error::new(io::ErrorKind::PermissionDenied, why);
        let metadata = std::fs::symlink_metadata(dir)?;
        if !metadata.is_dir() {
            return Err(refuse("it is not a directory".into()));
        }
        if metadata.mode() & 0o077 != 0 {
            return Err(refuse(format!("its permissions are {:o}; they must be 700", metadata.mode() & 0o777)));
        }
        let user = tempfile::tempfile_in(dir)?.metadata()?.uid();
        if metadata.uid() != user {
            return Err(refuse(format!("it belongs to user {}", metadata.uid())));
        }
    }
    Ok(())
}
