use allot_shared::release::{self, ListedRelease};
use semver::Version;

use crate::{
    error::{Result, UpdateError},
    source::Source,
    updater::Updater,
};

/// Which published releases a lookup counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Channel {
    /// Stable releases only.
    Stable,
    /// Stable releases and pre-releases such as `0.7.0-beta.1`, whichever is the highest version.
    Beta,
}

impl Channel {
    /// The channel for a switch that turns betas on.
    pub fn with_beta(beta: bool) -> Self {
        if beta { Self::Beta } else { Self::Stable }
    }

    /// Whether a release of `version` belongs to this channel.
    pub fn includes(self, version: &Version) -> bool {
        self == Self::Beta || version.pre.is_empty()
    }
}

/// A published release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    /// The version, which has no build metadata, and a pre-release part only on
    /// [`Channel::Beta`].
    pub version: Version,
    /// The git tag, `v<version>`.
    pub tag: String,
    /// The release's page, for a notice or a failure to point at.
    pub page_url: String,
}

impl Release {
    /// The release named by `tag`, or `None` for a tag that is not `v` and a version of
    /// `channel`: `nightly`, or a pre-release such as `v0.7.0-beta.1` among stable ones.
    fn from_tag(source: &Source, channel: Channel, tag: &str) -> Option<Self> {
        let version = Version::parse(tag.strip_prefix('v')?).ok()?;
        if !channel.includes(&version) || !version.build.is_empty() {
            return None;
        }
        Some(Self::of(source, version))
    }

    fn of(source: &Source, version: Version) -> Self {
        let tag = release::tag(&version.to_string());
        Self {
            page_url: source.page_url(&tag),
            version,
            tag,
        }
    }
}

/// What the newest release means for the installed version.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Check {
    /// A release of the channel newer than the installed version.
    Newer(Release),
    /// Nothing to offer: the channel's newest release is the installed version or older, or the
    /// answer named no release of the channel at all and so says nothing.
    NotNewer {
        /// The channel's newest release, when there is one.
        latest: Option<Release>,
    },
}

impl Updater {
    /// Finds the newest release of `channel` with one request and compares it with `installed`.
    ///
    /// - [`Channel::Stable`] asks where `releases/latest` points. The redirect is read, never
    ///   followed: no page of the repository is fetched. GitHub leaves drafts and pre-releases
    ///   out of "latest" itself, and a tag that is not a plain `vX.Y.Z` is ignored here as well.
    /// - [`Channel::Beta`] asks for the list of releases and takes the highest version in it. The
    ///   list names published releases only, never a bare tag, and drafts are skipped here too.
    ///   The tag alone says what is a pre-release, not GitHub's mark for it.
    ///
    /// # Errors
    ///
    /// Fails when the server cannot be reached or does not answer with a redirect to a tag, or
    /// with a list of releases.
    pub fn check(&self, installed: &Version, channel: Channel) -> Result<Check> {
        let newest = match channel {
            Channel::Stable => Release::from_tag(&self.source, channel, &self.latest_tag()?),
            Channel::Beta => self
                .listed()?
                .iter()
                .filter(|listed| !listed.draft)
                .filter_map(|listed| Release::from_tag(&self.source, channel, &listed.tag_name))
                .max_by(|one, other| one.version.cmp(&other.version)),
        };
        Ok(match newest {
            Some(release) if release.version > *installed => Check::Newer(release),
            latest => Check::NotNewer { latest },
        })
    }

    /// The release of `version` without asking the server, for installing a chosen version.
    /// A version that was never published shows as a missing file when it is fetched.
    pub fn release(&self, version: Version) -> Release {
        Release::of(&self.source, version)
    }

    /// The newest entries of the list of releases.
    fn listed(&self) -> Result<Vec<ListedRelease>> {
        let url = self.source.list_url();
        let response = self.get(&self.lookup_agent, &url)?;
        let status = response.status().as_u16();
        if status != 200 {
            return Err(UpdateError::Status { url, status });
        }
        let mut json = Vec::new();
        let limit = self.limits.max_list_bytes;
        self.copy_body(&url, "the list of releases", response, limit, |chunk| {
            json.extend_from_slice(chunk);
            Ok(())
        })?;
        ListedRelease::parse_list(&json).map_err(|error| UpdateError::BadList {
            url,
            reason: error.to_string(),
        })
    }

    fn latest_tag(&self) -> Result<String> {
        let url = self.source.latest_url();
        let response = self.get(&self.lookup_agent, &url)?;
        let status = response.status();
        let bad = |reason: String| UpdateError::BadLatest {
            url: url.clone(),
            reason,
        };
        if status.is_client_error() || status.is_server_error() {
            return Err(UpdateError::Status {
                url: url.clone(),
                status: status.as_u16(),
            });
        }
        if !status.is_redirection() {
            return Err(bad(format!("it answered {status} instead of a redirect")));
        }
        let location = response
            .headers()
            .get("location")
            .and_then(|value| value.to_str().ok())
            .ok_or_else(|| bad("the redirect has no usable Location".to_owned()))?;
        tag_in(location).map(str::to_owned).ok_or_else(|| {
            bad(format!(
                "it redirected to {location}, which is not a release tag"
            ))
        })
    }
}

/// The tag in `…/tag/<tag>`, the last two parts of where `releases/latest` redirects to.
fn tag_in(location: &str) -> Option<&str> {
    let path = location.split(['?', '#']).next()?.trim_end_matches('/');
    let mut parts = path.rsplit('/');
    let tag = parts.next().filter(|tag| !tag.is_empty())?;
    (parts.next()? == "tag").then_some(tag)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_tag_in_reads_absolute_and_relative_locations() {
        assert_eq!(
            tag_in("https://github.com/meh7an/allot/releases/tag/v0.6.0"),
            Some("v0.6.0")
        );
        assert_eq!(tag_in("/meh7an/allot/releases/tag/v0.6.0/"), Some("v0.6.0"));
        assert_eq!(tag_in("/tag/v1.0.0?x=1#y"), Some("v1.0.0"));
    }

    #[test]
    fn test_tag_in_refuses_other_locations() {
        for location in [
            "",
            "https://github.com/meh7an/allot/releases",
            "https://github.com/meh7an/allot/releases/latest",
            "https://github.com/meh7an/allot/releases/tag/",
            "tag",
        ] {
            assert_eq!(tag_in(location), None, "{location}");
        }
    }

    #[test]
    fn test_release_from_tag_takes_only_plain_versions_when_stable() {
        let source = Source::github();
        let release = Release::from_tag(&source, Channel::Stable, "v0.7.1").unwrap();
        assert_eq!(release.version, Version::new(0, 7, 1));
        assert_eq!(release.tag, "v0.7.1");
        assert_eq!(
            release.page_url,
            "https://github.com/meh7an/allot/releases/tag/v0.7.1"
        );
        for tag in [
            "v0.7.0-beta.1",
            "v0.7.0+build",
            "0.7.0",
            "nightly",
            "v0.7",
            "v01.0.0",
            "V0.7.0",
            "v",
        ] {
            let release = Release::from_tag(&source, Channel::Stable, tag);
            assert_eq!(release, None, "{tag}");
        }
    }

    #[test]
    fn test_release_from_tag_takes_pre_releases_among_betas_but_no_other_tag() {
        let source = Source::github();
        for tag in ["v0.7.0-beta.1", "v0.7.0-rc.2", "v0.7.0"] {
            let release = Release::from_tag(&source, Channel::Beta, tag).unwrap();
            assert_eq!(release.tag, tag);
        }
        for tag in [
            "v0.7.0-beta.1+build",
            "0.7.0-beta.1",
            "nightly",
            "v0.7-beta.1",
        ] {
            let release = Release::from_tag(&source, Channel::Beta, tag);
            assert_eq!(release, None, "{tag}");
        }
    }
}
