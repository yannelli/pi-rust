//! Semantic versions and conventional commit classification.

use std::fmt;
use std::str::FromStr;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    /// Pre-release label without the leading `-`, for example `rc.1`.
    pub pre: Option<String>,
    /// `N` of a dev build `1.4.2+dev.N`: the commits since the stable release 1.4.2.
    pub dev: Option<u64>,
}

impl FromStr for Version {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let text = text.trim().trim_start_matches('v');
        let (text, dev) = match text.split_once('+') {
            Some((text, build)) => {
                let number = build.strip_prefix("dev.").and_then(|number| number.parse().ok());
                (text, Some(number.ok_or_else(|| format!("invalid build {build}; expected dev.N"))?))
            }
            None => (text, None),
        };
        let (core, pre) = match text.split_once('-') {
            Some((core, pre)) => (core, Some(pre.to_string())),
            None => (text, None),
        };
        let parts: Vec<&str> = core.split('.').collect();
        let number = |part: &str| -> Result<u64, String> {
            if part.is_empty() || (part.len() > 1 && part.starts_with('0')) {
                return Err(format!("invalid version number in {text}"));
            }
            part.parse().map_err(|_| format!("invalid version number in {text}"))
        };
        if parts.len() != 3 {
            return Err(format!("expected MAJOR.MINOR.PATCH, got {text}"));
        }
        if pre.as_deref().is_some_and(|pre| {
            pre.is_empty() || !pre.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
        }) {
            return Err(format!("invalid pre-release label in {text}"));
        }
        Ok(Self { major: number(parts[0])?, minor: number(parts[1])?, patch: number(parts[2])?, pre, dev })
    }
}

impl fmt::Display for Version {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}.{}.{}", self.major, self.minor, self.patch)?;
        if let Some(pre) = &self.pre {
            write!(formatter, "-{pre}")?;
        }
        if let Some(dev) = self.dev {
            write!(formatter, "+dev.{dev}")?;
        }
        Ok(())
    }
}

impl Version {
    /// The release tag. Dev builds are tagged `v1.4.2-dev.7`, because a `+` needs escaping in URLs.
    pub fn tag(&self) -> String {
        format!("v{self}").replace('+', "-")
    }

    /// The dev build of a commit that is `commits` after this stable release.
    pub fn dev_build(self, commits: u64) -> Self {
        Self { dev: Some(commits), ..self }
    }

    /// Whether both versions have the same major and minor version.
    pub fn shares_line_with(&self, other: &Version) -> bool {
        (self.major, self.minor) == (other.major, other.minor)
    }

    pub fn check_release(&self, upstream: &Version) -> Result<(), String> {
        if !self.shares_line_with(upstream) || self.patch < upstream.patch {
            return Err(format!(
                "version {self} must match the major and minor of syncedVersion {upstream} in docs/parity/upstream.json and have a patch of at least {}",
                upstream.patch
            ));
        }
        Ok(())
    }

    pub fn plan_release(self, upstream: &Version, tagged: bool, release_due: bool) -> Result<Option<Self>, String> {
        if tagged && !release_due {
            return Ok(None);
        }
        let version = if (self.major, self.minor, self.patch) < (upstream.major, upstream.minor, upstream.patch) {
            Self { pre: None, ..upstream.clone() }
        } else if !tagged {
            // Keep a valid first release as-is, including its pre-release label.
            self
        } else {
            // A tagged 1.4.2-rc.1 is followed by 1.4.2.
            let patch = if self.pre.is_some() { self.patch } else { self.patch + 1 };
            Self { patch, pre: None, ..self }
        };
        version.check_release(upstream)?;
        Ok(Some(version))
    }
}

/// Changelog sections, in display order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Section {
    Breaking,
    Added,
    Changed,
    Fixed,
}

impl Section {
    pub fn title(self) -> &'static str {
        match self {
            Self::Breaking => "Breaking Changes",
            Self::Added => "Added",
            Self::Changed => "Changed",
            Self::Fixed => "Fixed",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Commit {
    pub hash: String,
    pub subject: String,
    pub body: String,
}

/// A releasable change parsed from a conventional commit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub section: Section,
    pub scope: Option<String>,
    pub description: String,
    pub hash: String,
    /// GitHub logins of the `Thanks:` trailers, without the `@`.
    pub thanks: Vec<String>,
}

/// The logins in `Thanks: @user` trailers. One line can name several, as in `Thanks: @a, @b`.
/// As in git, trailers are the last paragraph of the message; a `Thanks:` line above it is text.
fn thanked_logins(body: &str) -> Vec<String> {
    let is_login = |name: &&str| {
        !name.is_empty() && name.len() <= 39 && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    };
    let mut logins: Vec<String> = Vec::new();
    let lines: Vec<&str> = body.trim_end().lines().collect();
    let block_start = lines.iter().rposition(|line| line.trim().is_empty()).map_or(0, |blank| blank + 1);
    let trailers = lines[block_start..].iter().filter_map(|line| line.trim().strip_prefix("Thanks:"));
    let names = trailers.flat_map(|names| names.split([',', ' '])).filter_map(|name| name.strip_prefix('@'));
    for login in names.filter(is_login) {
        if !logins.iter().any(|known| known.eq_ignore_ascii_case(login)) {
            logins.push(login.to_string());
        }
    }
    logins
}

/// Parse `type(scope)!: description`. Returns `None` for commits that do not
/// trigger a release (docs, chore, ci, test, refactor, style, build, release commits).
pub fn classify(commit: &Commit) -> Option<Change> {
    let (head, description) = commit.subject.split_once(':')?;
    let description = description.trim();
    let bang = head.ends_with('!');
    let head = head.trim_end_matches('!');
    let (kind, scope) = match head.split_once('(') {
        Some((kind, rest)) => (kind, rest.strip_suffix(')').map(String::from)),
        None => (head, None),
    };
    let breaking_note =
        commit.body.lines().any(|line| line.starts_with("BREAKING CHANGE:") || line.starts_with("BREAKING-CHANGE:"));
    let breaking = bang || breaking_note;
    let section = match kind.trim().to_ascii_lowercase().as_str() {
        _ if breaking => Section::Breaking,
        "feat" => Section::Added,
        "fix" | "revert" => Section::Fixed,
        "perf" => Section::Changed,
        _ => return None,
    };
    if description.is_empty() {
        return None;
    }
    Some(Change {
        section,
        scope,
        description: description.to_string(),
        hash: commit.hash.clone(),
        thanks: thanked_logins(&commit.body),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn commit(subject: &str, body: &str) -> Commit {
        Commit { hash: "abc1234".into(), subject: subject.into(), body: body.into() }
    }

    #[test]
    fn parses_and_formats_versions() {
        assert_eq!("v1.2.3".parse::<Version>().unwrap().to_string(), "1.2.3");
        assert_eq!("1.2.3-rc.1".parse::<Version>().unwrap().pre.as_deref(), Some("rc.1"));
        assert!("1.2".parse::<Version>().is_err());
        assert!("01.2.3".parse::<Version>().is_err());
        assert!("1.2.3-".parse::<Version>().is_err());
        let dev = "1.4.2+dev.7".parse::<Version>().unwrap();
        assert_eq!((dev.to_string().as_str(), dev.tag().as_str()), ("1.4.2+dev.7", "v1.4.2-dev.7"));
        assert_eq!("v1.4.2".parse::<Version>().unwrap().dev_build(7), dev);
        assert_eq!("1.4.2".parse::<Version>().unwrap().tag(), "v1.4.2");
        assert!("1.4.2+abc".parse::<Version>().is_err());
    }

    #[test]
    fn next_release_follows_the_upstream_line() {
        let next = |current: &str, upstream: &str| {
            let current: Version = current.parse().unwrap();
            current.plan_release(&upstream.parse().unwrap(), true, true).unwrap().unwrap().to_string()
        };
        assert_eq!(next("0.13.47", "1.4.0"), "1.4.0");
        assert_eq!(next("1.4.0", "1.4.0"), "1.4.1");
        assert_eq!(next("1.4.3", "1.4.7"), "1.4.7");
        assert_eq!(next("1.4.9", "1.4.2"), "1.4.10");
        assert_eq!(next("1.4.9", "1.5.2"), "1.5.2");
        assert_eq!(next("1.4.9", "2.0.0-rc.1"), "2.0.0");
        assert_eq!(next("1.4.2-rc.1", "1.4.0"), "1.4.2");
        let newer: Version = "1.5.0".parse().unwrap();
        assert!(newer.plan_release(&"1.4.0".parse().unwrap(), true, true).is_err());
        assert!("1.4.9".parse::<Version>().unwrap().shares_line_with(&"1.4.0".parse().unwrap()));
        assert!(!"1.5.0".parse::<Version>().unwrap().shares_line_with(&"1.4.0".parse().unwrap()));
    }

    #[test]
    fn releases_must_match_the_upstream_line_and_patch_floor() {
        let upstream = "1.4.7".parse().unwrap();
        let check = |version: &str| version.parse::<Version>().unwrap().check_release(&upstream);
        assert!(check("1.4.1").is_err());
        assert!(check("1.4.6-rc.1").is_err());
        assert!(check("1.4.7-rc.1").is_ok());
        assert!(check("1.4.7").is_ok());
        assert!(check("1.4.8").is_ok());
        assert!(check("1.3.9").is_err());
        assert!(check("2.4.7").is_err());
    }

    #[test]
    fn untagged_releases_keep_valid_versions_or_start_at_the_floor() {
        let upstream = "1.4.7".parse().unwrap();
        let plan = |version: &str| version.parse::<Version>().unwrap().plan_release(&upstream, false, false);
        for (current, expected) in
            [("0.13.48", "1.4.7"), ("1.4.1", "1.4.7"), ("1.4.7-rc.1", "1.4.7-rc.1"), ("1.4.8", "1.4.8")]
        {
            assert_eq!(plan(current).unwrap(), Some(expected.parse().unwrap()));
        }
        assert!(plan("1.5.0").is_err());
    }

    #[test]
    fn a_parity_change_alone_does_not_trigger_a_release() {
        let current: Version = "1.4.0".parse().unwrap();
        assert_eq!(current.plan_release(&"1.5.0".parse().unwrap(), true, false).unwrap(), None);
    }

    #[test]
    fn thanks_trailers_name_github_logins() {
        let thanks = |body: &str| classify(&commit("fix: crash", body)).unwrap().thanks;
        assert_eq!(thanks("Fixes a crash.\n\nThanks: @rgaricano"), ["rgaricano"]);
        assert_eq!(thanks("Thanks: @a-b, @c\nThanks: @C @d"), ["a-b", "c", "d"]);
        assert!(thanks("Thanks to @someone for the report").is_empty());
        assert!(thanks("Thanks: someone, @bad/name, @").is_empty());
        assert!(thanks("Thanks: @quoted\n\nThe fix keeps the old path.").is_empty());
        assert_eq!(thanks("Thanks: @quoted\n\nFixes it.\n\nRefs: #622\nThanks: @real\n"), ["real"]);
        assert_eq!(thanks("Thanks: @quoted\r\n\r\nThanks: @real\r\n"), ["real"]);
        assert_eq!(thanks("Thanks: @quoted\n \t \nThanks: @real"), ["real"]);
    }

    #[test]
    fn classifies_conventional_commits() {
        let feat = classify(&commit("feat(tui): add model picker", "")).unwrap();
        assert_eq!((feat.section, feat.scope.as_deref()), (Section::Added, Some("tui")));
        assert_eq!(classify(&commit("fix: handle empty input", "")).unwrap().section, Section::Fixed);
        assert_eq!(classify(&commit("feat!: drop old flag", "")).unwrap().section, Section::Breaking);
        assert_eq!(classify(&commit("refactor: tidy", "BREAKING CHANGE: renamed")).unwrap().section, Section::Breaking);
        assert_eq!(classify(&commit("docs: readme", "")), None);
        assert_eq!(classify(&commit("chore(release): v1.0.0", "")), None);
        assert_eq!(classify(&commit("Merge branch main", "")), None);
        let changes: Vec<Change> =
            ["fix: a", "feat: b", "docs: c"].iter().filter_map(|subject| classify(&commit(subject, ""))).collect();
        assert_eq!(changes.len(), 2);
    }
}
