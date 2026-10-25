use std::path::Path;

use devledger_domain::repositories::{MAX_REPOSITORY_NAME_LEN, RepositoryName};

const FALLBACK_NAME: &str = "repository";

/// Derives a valid display name from a directory path.
///
/// Directory names can be non-UTF-8, contain control characters, or be
/// missing (the filesystem root), so this never fails.
pub fn name_from_path(path: &Path) -> RepositoryName {
    let raw = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let cleaned: String = raw
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(MAX_REPOSITORY_NAME_LEN)
        .collect();
    RepositoryName::new(&cleaned)
        .or_else(|_| RepositoryName::new(FALLBACK_NAME))
        .expect("the fallback name is valid")
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn uses_the_directory_name() {
        assert_eq!(
            name_from_path(Path::new("/src/my project")).as_str(),
            "my project"
        );
    }

    #[test]
    fn falls_back_when_there_is_no_usable_name() {
        assert_eq!(name_from_path(Path::new("/")).as_str(), "repository");
        assert_eq!(
            name_from_path(Path::new("/src/\n\t")).as_str(),
            "repository"
        );
    }

    #[test]
    fn survives_non_utf8_and_overlong_names() {
        let odd = PathBuf::from(OsString::from_vec(b"/src/bad\xffname".to_vec()));
        assert!(name_from_path(&odd).as_str().starts_with("bad"));

        let long = format!("/src/{}", "x".repeat(MAX_REPOSITORY_NAME_LEN + 50));
        assert_eq!(
            name_from_path(Path::new(&long)).as_str().chars().count(),
            MAX_REPOSITORY_NAME_LEN
        );
    }
}
