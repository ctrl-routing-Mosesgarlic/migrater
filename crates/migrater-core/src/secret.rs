//! Secrets travel wrapped and are only ever displayed redacted (R8).
use std::fmt;

use zeroize::Zeroize;

/// A connection string or password. `Debug` and `Display` print `***`, and
/// the memory is zeroed on drop.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: String) -> Self {
        Self(value)
    }

    /// The only way to read the value, so every use is easy to find.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("***")
    }
}

impl fmt::Display for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("***")
    }
}

/// The only displayable form of a connection: backend, user, host, port and
/// database, never a password, query string or token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RedactedTarget(String);

impl RedactedTarget {
    /// From a URL such as `postgres://user:pass@host:5432/db?sslmode=x`.
    ///
    /// ```
    /// use migrater_core::{RedactedTarget, Secret};
    /// let url = Secret::new("postgres://app:hunter2@db:5432/shop?password=x".into());
    /// let shown = RedactedTarget::from_url(&url).to_string();
    /// assert_eq!(shown, "postgres://app@db:5432/shop");
    /// assert!(!shown.contains("hunter2"));
    /// ```
    pub fn from_url(url: &Secret) -> Self {
        let raw = url.expose();
        let Some((scheme, rest)) = raw.split_once("://") else {
            return Self("<unparsable connection URL>".into());
        };
        let rest = rest.split(['?', '#']).next().unwrap_or_default();
        let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
        let (userinfo, host) = match authority.rsplit_once('@') {
            Some((userinfo, host)) => (Some(userinfo), host),
            None => (None, authority),
        };
        let user = userinfo
            .map(|info| info.split(':').next().unwrap_or_default())
            .filter(|user| !user.is_empty());
        let mut shown = format!("{scheme}://");
        if let Some(user) = user {
            shown.push_str(user);
            shown.push('@');
        }
        shown.push_str(host);
        if !path.is_empty() {
            shown.push('/');
            shown.push_str(path);
        }
        Self(shown)
    }

    /// A SQLite file path.
    pub fn sqlite(path: &std::path::Path) -> Self {
        Self(format!("sqlite://{}", path.display()))
    }
}

impl fmt::Display for RedactedTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_never_print() {
        let secret = Secret::new("mysql://root:planted-password@h/db".into());
        assert_eq!(format!("{secret} {secret:?}"), "*** ***");
        let target = RedactedTarget::from_url(&secret).to_string();
        assert!(!target.contains("planted-password"));
        assert_eq!(target, "mysql://root@h/db");
        let odd = Secret::new("mongodb://u:p@a:1,b:2/db?replicaSet=rs&authSource=x".into());
        assert_eq!(
            RedactedTarget::from_url(&odd).to_string(),
            "mongodb://u@a:1,b:2/db"
        );
    }
}
