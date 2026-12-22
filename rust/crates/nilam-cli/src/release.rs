//! Finds the latest published release, and fetches its files.

use nilam_core::semver;
use nilam_net::Request;

/// GitHub's servers, or a stand-in for tests.
#[derive(Clone, Copy)]
pub struct Site {
    pub host: &'static str,
    pub port: u16,
    pub secure: bool,
}

const REPOSITORY: &str = "/jithin-jz/nilam";

#[derive(Debug, PartialEq, Eq)]
pub enum Latest {
    Release(Release),
    /// The repository is there, but nothing has been published.
    None,
    Unreachable,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Release {
    /// Such as `v3.0.0`.
    pub tag: String,
    /// The same, as it is written in an address.
    in_address: String,
}

impl Release {
    pub fn version(&self) -> &str {
        semver::from_tag(&self.tag)
    }
}

impl Site {
    pub const GITHUB: Self = Self {
        host: "github.com",
        port: 443,
        secure: true,
    };

    /// The address of the repository, for a person.
    pub fn address(self) -> String {
        format!("https://{}{REPOSITORY}", self.host)
    }

    /// `/releases/latest` sends to `/releases/tag/v3.0.0` when there is a release,
    /// and to plain `/releases` when there is none. Unlike GitHub's API, asking
    /// for that needs no JSON and has no limit per hour.
    pub fn latest(self) -> Latest {
        let path = format!("{REPOSITORY}/releases/latest");
        match self.request(&path).answer() {
            Ok(answer) => match (answer.status, answer.location) {
                (200..400, Some(location)) => release_in(&location).map_or(Latest::None, Latest::Release),
                // GitHub was reached, and has no such page: nothing to send to.
                (200..400 | 404, _) => Latest::None,
                _ => Latest::Unreachable,
            },
            Err(_) => Latest::Unreachable,
        }
    }

    /// # Errors
    /// In words, for a person.
    pub fn download(self, release: &Release, file: &str) -> Result<Vec<u8>, String> {
        let path = format!("{REPOSITORY}/releases/download/{}/{file}", release.in_address);
        self.request(&path).bytes()
    }

    fn request(self, path: &str) -> Request<'_> {
        Request {
            host: self.host,
            port: self.port,
            secure: self.secure,
            path,
            user_agent: "nilam-cli",
        }
    }
}

fn release_in(location: &str) -> Option<Release> {
    const MARKER: &str = "/releases/tag/";
    let at = location.to_ascii_lowercase().find(MARKER)?;
    let in_address = location[at + MARKER.len()..].trim_matches('/');
    let tag = unescaped(in_address);
    let tag = tag.trim_matches('/');
    (!tag.is_empty()).then(|| Release {
        tag: tag.to_owned(),
        in_address: in_address.to_owned(),
    })
}

/// Turns `%20` back into what it stands for.
fn unescaped(text: &str) -> String {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let Some((&first, others)) = rest.split_first() {
        let digit = |at: usize| others.get(at).and_then(|&d| char::from(d).to_digit(16));
        if let (b'%', Some(high), Some(low)) = (first, digit(0), digit(1)) {
            bytes.extend(u8::try_from(high * 16 + low));
            rest = &others[2..];
        } else {
            bytes.push(first);
            rest = others;
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// Reads one entry of a file as `sha256sum` writes it: the checksum, spaces, then
/// the name, which may have a `*` before it.
pub fn checksum_of<'a>(file: &str, sums: &'a str) -> Option<&'a str> {
    let sums = sums.trim_start_matches('\u{feff}');
    sums.lines().find_map(|line| {
        let mut parts = line.split([' ', '\t']).filter(|part| !part.is_empty());
        let checksum = parts.next()?;
        let name = parts.next_back()?.trim_start_matches('*');
        name.eq_ignore_ascii_case(file).then_some(checksum)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_release_is_read_from_the_address() {
        let tag = |location: &str| release_in(location).map(|release| (release.tag, release.in_address));
        let github = "https://github.com/jithin-jz/nilam/releases";
        let pair = |a: &str, b: &str| Some((a.to_owned(), b.to_owned()));
        assert_eq!(tag(&format!("{github}/tag/v2.3.2")), pair("v2.3.2", "v2.3.2"));
        assert_eq!(tag(&format!("{github}/Tag/v2.3.2/")), pair("v2.3.2", "v2.3.2"));
        assert_eq!(tag(&format!("{github}/tag/v3%2B1%")), pair("v3+1%", "v3%2B1%"));
        assert_eq!(tag(github), None);
        assert_eq!(tag(&format!("{github}/tag/")), None);
    }

    #[test]
    fn a_checksum_is_found_by_name() {
        let sums = "aa11  Nilam-3.0.0.zip\r\n\r\nlonely\r\nBB22 *Install.ps1\n";
        assert_eq!(checksum_of("install.ps1", sums), Some("BB22"));
        assert_eq!(checksum_of("Nilam-3.0.0.zip", sums), Some("aa11"));
        assert_eq!(checksum_of("lonely", sums), None);
        assert_eq!(checksum_of("ps1", sums), None);
    }
}
