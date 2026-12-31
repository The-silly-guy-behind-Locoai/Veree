//! What a manifest may name to git. Every string that reaches `git`'s
//! command line or becomes a folder name is checked here; selfhost/driver/
//! manifest.vr checks the same.

/// `https://`, `ssh://`, `file:///` or `git@host:path`, with no host, user
/// or path that could be read as an option.
pub fn is_git_address(url: &str) -> bool {
    if url
        .bytes()
        .any(|b| b <= b' ' || b == 127 || b == b'"' || b == b'\\')
    {
        return false;
    }
    if let Some(rest) = url.strip_prefix("file://") {
        return rest.starts_with('/');
    }
    if let Some(rest) = url.strip_prefix("git@") {
        let Some((host, path)) = rest.split_once(':') else {
            return false;
        };
        return !host.is_empty()
            && !host.contains('/')
            && !host.starts_with('-')
            && !path.is_empty()
            && !path.starts_with('-');
    }
    let Some(rest) = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("ssh://"))
    else {
        return false;
    };
    let authority = rest.split('/').next().unwrap_or("");
    let host = authority.rsplit('@').next().unwrap_or("");
    !authority.starts_with('-') && !host.is_empty() && !host.starts_with('-')
}

/// Letters, digits and `. _ / + -`, not starting with `-` or `/`.
pub fn is_tag(tag: &str) -> bool {
    let plain = |b: u8| b.is_ascii_alphanumeric() || b"._/+-".contains(&b);
    !tag.is_empty() && tag.bytes().all(plain) && !tag.starts_with(['-', '/']) && !tag.contains("..")
}

pub fn is_rev(rev: &str) -> bool {
    (7..=64).contains(&rev.len()) && rev.bytes().all(|b| b.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_and_refs() {
        for ok in [
            "https://example.com/a.git",
            "ssh://git@example.com:22/a",
            "git@example.com:me/a.git",
            "file:///tmp/a",
        ] {
            assert!(is_git_address(ok), "{ok}");
        }
        for bad in [
            "-upload-pack=x",
            "ext::sh -c id",
            "http://example.com/a",
            "git://example.com/a",
            "ssh://-oProxyCommand=id/a",
            "ssh://me@-oProxyCommand=id/a",
            "git@-o:a",
            "git@host:-a",
            "file://relative",
            "https://",
            "../a",
        ] {
            assert!(!is_git_address(bad), "{bad}");
        }
        assert!(is_tag("v1.2.0") && !is_tag("-x") && !is_tag("a..b") && !is_tag("a^"));
        assert!(is_rev("0123abc") && !is_rev("--all") && !is_rev("abc"));
    }
}
