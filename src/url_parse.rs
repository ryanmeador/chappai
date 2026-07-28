use anyhow::{Context, Result, bail};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedUrl {
    pub scheme: String,
    pub host: String,
    pub port: Option<u16>,
    pub path: String,
    pub had_userinfo: bool,
    pub had_query_or_fragment: bool,
}

impl ParsedUrl {
    pub fn parse(value: &str) -> Result<Self> {
        let (scheme, remainder) = value.split_once("://").context("URL is missing a scheme")?;
        if scheme.is_empty() {
            bail!("URL scheme is empty");
        }
        if !scheme
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || "+-.".contains(character))
        {
            bail!("URL scheme is malformed");
        }
        let authority_end = remainder.find(['/', '?', '#']).unwrap_or(remainder.len());
        let authority = &remainder[..authority_end];
        let tail = &remainder[authority_end..];
        let path_end = tail.find(['?', '#']).unwrap_or(tail.len());
        let path = &tail[..path_end];
        if authority.is_empty() {
            bail!("URL host is empty");
        }
        let (authority, had_userinfo) = authority
            .rsplit_once('@')
            .map(|(_, value)| (value, true))
            .unwrap_or((authority, false));
        let (host, port) = if let Some(bracketed) = authority.strip_prefix('[') {
            let end = bracketed.find(']').context("IPv6 URL host is malformed")?;
            let host = &bracketed[..end];
            let suffix = &bracketed[end + 1..];
            let port = if suffix.is_empty() {
                None
            } else {
                Some(
                    suffix
                        .strip_prefix(':')
                        .context("IPv6 URL port is malformed")?
                        .parse()
                        .context("URL port is invalid")?,
                )
            };
            (host, port)
        } else if let Some((host, port)) = authority.rsplit_once(':') {
            if host.contains(':') {
                bail!("URL host is malformed");
            }
            (host, Some(port.parse().context("URL port is invalid")?))
        } else {
            (authority, None)
        };
        if !valid_host(host) {
            bail!("URL host is malformed");
        }
        Ok(Self {
            scheme: scheme.to_ascii_lowercase(),
            host: host.to_ascii_lowercase(),
            port,
            path: normalize_path(path)?.trim_end_matches('/').to_owned(),
            had_userinfo,
            had_query_or_fragment: path_end != tail.len(),
        })
    }

    pub fn authority(&self) -> String {
        let host = if self.host.contains(':') {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        };
        self.port
            .map(|port| format!("{host}:{port}"))
            .unwrap_or(host)
    }

    pub fn canonical_authority(&self) -> String {
        let default_port = matches!(
            (self.scheme.as_str(), self.port),
            ("http", Some(80)) | ("https", Some(443)) | ("ssh", Some(22))
        );
        if default_port {
            if self.host.contains(':') {
                format!("[{}]", self.host)
            } else {
                self.host.clone()
            }
        } else {
            self.authority()
        }
    }
}

fn normalize_path(path: &str) -> Result<String> {
    let absolute = path.starts_with('/');
    let mut segments = Vec::new();
    for segment in path.split('/') {
        let segment = normalize_percent_encoding(segment)?;
        match segment.as_str() {
            "" | "." => {}
            ".." => {
                segments.pop();
            }
            _ => segments.push(segment),
        }
    }
    let normalized = segments.join("/");
    Ok(if absolute && !normalized.is_empty() {
        format!("/{normalized}")
    } else {
        normalized
    })
}

fn normalize_percent_encoding(value: &str) -> Result<String> {
    let bytes = value.as_bytes();
    let mut result = String::new();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            if index + 2 >= bytes.len() {
                bail!("URL percent encoding is malformed");
            }
            let encoded = std::str::from_utf8(&bytes[index + 1..index + 3])?;
            let byte =
                u8::from_str_radix(encoded, 16).context("URL percent encoding is malformed")?;
            let character = byte as char;
            if character.is_ascii_alphanumeric() || "-._~".contains(character) {
                result.push(character);
            } else {
                result.push('%');
                result.push_str(&format!("{byte:02X}"));
            }
            index += 3;
        } else {
            let character = value[index..]
                .chars()
                .next()
                .context("URL path is malformed")?;
            result.push(character);
            index += character.len_utf8();
        }
    }
    Ok(result)
}

fn valid_host(host: &str) -> bool {
    if host.parse::<std::net::IpAddr>().is_ok() {
        return true;
    }
    !host.is_empty()
        && host.is_ascii()
        && host.split('.').all(|label| {
            !label.is_empty()
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .chars()
                    .all(|character| character.is_ascii_alphanumeric() || character == '-')
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_userinfo_ports_and_ipv6() {
        let parsed = ParsedUrl::parse("https://user:secret@Example.com:8443/path").unwrap();
        assert_eq!(parsed.host, "example.com");
        assert_eq!(parsed.port, Some(8443));
        assert!(parsed.had_userinfo);
        assert!(!parsed.had_query_or_fragment);
        assert_eq!(ParsedUrl::parse("http://[::1]:2019").unwrap().host, "::1");
        let parsed = ParsedUrl::parse("https://user:secret@example.com/repo.git?token=x").unwrap();
        assert_eq!(parsed.path, "/repo.git");
        assert!(parsed.had_query_or_fragment);
        assert_eq!(
            ParsedUrl::parse("https://example.com:443/repo")
                .unwrap()
                .canonical_authority(),
            "example.com"
        );
        assert!(ParsedUrl::parse("http://host:443:80").is_err());
        assert_eq!(
            ParsedUrl::parse("https://example.com/acme/./x/../%61pp")
                .unwrap()
                .path,
            "/acme/app"
        );
    }
}
