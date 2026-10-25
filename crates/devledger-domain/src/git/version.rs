use std::fmt;

/// A Git release number, compared numerically.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct GitVersion {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

impl GitVersion {
    #[must_use]
    pub const fn new(major: u32, minor: u32, patch: u32) -> Self {
        Self {
            major,
            minor,
            patch,
        }
    }

    /// Parses the output of `git --version`, for example `git version 2.43.0`
    /// or `git version 2.39.3 (Apple Git-145)`.
    #[must_use]
    pub fn parse_output(output: &str) -> Option<Self> {
        let number = output
            .trim()
            .strip_prefix("git version ")?
            .split_whitespace()
            .next()?;
        let mut parts = number.split('.').map(|part| part.parse::<u32>().ok());
        let major = parts.next()??;
        let minor = parts.next()??;
        // Distribution suffixes such as `.windows.1` or `.rc0` are not part of the number.
        let patch = parts.next().flatten().unwrap_or(0);
        Some(Self {
            major,
            minor,
            patch,
        })
    }
}

impl fmt::Display for GitVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_common_formats() {
        assert_eq!(
            GitVersion::parse_output("git version 2.43.0\n"),
            Some(GitVersion::new(2, 43, 0))
        );
        assert_eq!(
            GitVersion::parse_output("git version 2.39.3 (Apple Git-145)"),
            Some(GitVersion::new(2, 39, 3))
        );
        assert_eq!(
            GitVersion::parse_output("git version 2.40.0.windows.1"),
            Some(GitVersion::new(2, 40, 0))
        );
        assert_eq!(
            GitVersion::parse_output("git version 2.45"),
            Some(GitVersion::new(2, 45, 0))
        );
    }

    #[test]
    fn rejects_other_text() {
        assert_eq!(GitVersion::parse_output("hello"), None);
        assert_eq!(GitVersion::parse_output("git version x.y"), None);
        assert_eq!(GitVersion::parse_output(""), None);
    }

    #[test]
    fn compares_numerically_not_lexically() {
        assert!(GitVersion::new(2, 9, 0) < GitVersion::new(2, 35, 0));
        assert!(GitVersion::new(2, 35, 1) > GitVersion::new(2, 35, 0));
    }
}
