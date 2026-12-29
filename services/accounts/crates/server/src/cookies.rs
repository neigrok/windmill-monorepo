use std::error::Error;
use std::fmt;

use axum::http::header::SET_COOKIE;
use axum::http::{HeaderMap, HeaderValue};
use domain::secrets::Token;
use domain::session::Session;

// The Domains the session cookie is or was set in, the live one first; "" is the host alone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CookieScopes(Vec<String>);

impl CookieScopes {
    // One named twice, in another case or with a leading dot, is one scope.
    pub fn new(live: &str, retired: &str) -> Result<Self, DomainRefused> {
        let mut scopes: Vec<String> = Vec::new();
        for named in [live, ""].into_iter().chain(retired.split(',')) {
            let domain = named.trim_matches([' ', '\t']);
            Self::check(domain)?;

            let is_known = scopes.iter().any(|scope| Self::filed(scope) == Self::filed(domain));
            if !is_known {
                scopes.push(domain.to_owned());
            }
        }

        Ok(Self(scopes))
    }

    pub fn live(&self) -> &str {
        self.0.first().map(String::as_str).unwrap_or_default()
    }

    // As a browser files a cookie's Domain.
    fn filed(domain: &str) -> String {
        domain.strip_prefix('.').unwrap_or(domain).to_ascii_lowercase()
    }

    fn check(domain: &str) -> Result<(), DomainRefused> {
        let refused = |reason| DomainRefused {
            domain: domain.to_owned(),
            reason,
        };
        if domain.is_empty() {
            return Ok(());
        }

        let is_named =
            domain.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.'));
        if !is_named {
            return Err(refused("is not a bare host name"));
        }

        let host = Self::filed(domain);
        if host.split('.').any(str::is_empty) {
            return Err(refused("has an empty label"));
        }
        let Some((_, last)) = host.rsplit_once('.') else {
            return Err(refused("is a single label, with no registrable domain"));
        };

        let is_decimal = last.bytes().all(|byte| byte.is_ascii_digit());
        let is_hex = last
            .strip_prefix("0x")
            .is_some_and(|digits| digits.bytes().all(|byte| byte.is_ascii_hexdigit()));
        if is_decimal || is_hex {
            return Err(refused("is an IP address"));
        }
        if last == "localhost" {
            return Err(refused("ends in localhost, with no registrable domain"));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DomainRefused {
    domain: String,
    reason: &'static str,
}

impl fmt::Display for DomainRefused {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "the session cookie's Domain {:?} {}",
            self.domain, self.reason
        )
    }
}

impl Error for DomainRefused {}

// What a browser keeps for the service, over HTTPS alone where the app is served so.
pub struct Cookies {
    scopes: CookieScopes,
    is_secure: bool,
}

impl Cookies {
    pub const SESSION: &str = "wm_session";
    pub const STATE: &str = "wm_oauth_state";
    // How long a person has at the provider's page.
    const STATE_SECONDS: u64 = 600;

    pub fn new(scopes: CookieScopes, is_secure: bool) -> Self {
        Self { scopes, is_secure }
    }

    // The live scope's comes first, since each app lifts the first it is sent; the others go, so none outlives a sign-in.
    pub fn set_session(&self, headers: &mut HeaderMap, token: &Token) {
        for (index, scope) in self.scopes.0.iter().enumerate() {
            let cookie = match index {
                0 => {
                    let seconds = Session::LIFETIME.as_secs();
                    self.cookie(Self::SESSION, token.as_str(), seconds, scope)
                }
                _ => self.cookie(Self::SESSION, "", 0, scope),
            };
            headers.append(SET_COOKIE, cookie);
        }
    }

    pub fn clear_session(&self, headers: &mut HeaderMap) {
        for scope in &self.scopes.0 {
            headers.append(SET_COOKIE, self.cookie(Self::SESSION, "", 0, scope));
        }
    }

    pub fn set_state(&self, headers: &mut HeaderMap, state: &Token) {
        let seconds = Self::STATE_SECONDS;
        headers.append(
            SET_COOKIE,
            self.cookie(Self::STATE, state.as_str(), seconds, self.scopes.live()),
        );
    }

    pub fn clear_state(&self, headers: &mut HeaderMap) {
        headers.append(
            SET_COOKIE,
            self.cookie(Self::STATE, "", 0, self.scopes.live()),
        );
    }

    fn cookie(&self, name: &str, value: &str, seconds: u64, scope: &str) -> HeaderValue {
        let secure = if self.is_secure { "; Secure" } else { "" };
        let domain = if scope.is_empty() {
            String::new()
        } else {
            format!("; Domain={scope}")
        };

        let cookie = format!(
            "{name}={value}; Max-Age={seconds}{domain}; Path=/{secure}; HttpOnly; SameSite=Lax"
        );
        let Ok(cookie) = HeaderValue::from_str(&cookie) else {
            unreachable!("a token is base64url and a scope a host name");
        };
        cookie
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cookies(headers: &HeaderMap) -> Vec<&str> {
        headers.get_all(SET_COOKIE).iter().map(|cookie| cookie.to_str().unwrap()).collect()
    }

    #[test]
    fn a_sign_in_sets_the_live_scope_first_and_expires_every_other() {
        let scopes = CookieScopes::new(
            "windmill.example",
            " .Windmill.example, api.windmill.example,",
        )
        .unwrap();
        let session = Cookies::new(scopes, true);

        let mut signed_in = HeaderMap::new();
        session.set_session(&mut signed_in, &Token::new("john-web".to_owned()));
        let mut signed_out = HeaderMap::new();
        session.clear_session(&mut signed_out);

        let host_expired = "wm_session=; Max-Age=0; Path=/; Secure; HttpOnly; SameSite=Lax";
        let retired_expired = "wm_session=; Max-Age=0; Domain=api.windmill.example; Path=/; Secure; HttpOnly; SameSite=Lax";
        assert_eq!(
            cookies(&signed_in),
            [
                "wm_session=john-web; Max-Age=7776000; Domain=windmill.example; Path=/; Secure; HttpOnly; SameSite=Lax",
                host_expired,
                retired_expired,
            ]
        );
        assert_eq!(
            cookies(&signed_out),
            [
                "wm_session=; Max-Age=0; Domain=windmill.example; Path=/; Secure; HttpOnly; SameSite=Lax",
                host_expired,
                retired_expired,
            ]
        );
    }

    #[test]
    fn a_domain_no_cookie_can_be_set_in_is_refused_by_its_reason() {
        let reasons = [
            "[::1]",
            "a_b.example",
            "a..example",
            "example",
            "10.0.0.1",
            "a.0x7f",
            "my.localhost",
        ]
        .map(|domain| CookieScopes::new(domain, "").unwrap_err().reason);

        assert_eq!(
            reasons,
            [
                "is not a bare host name",
                "is not a bare host name",
                "has an empty label",
                "is a single label, with no registrable domain",
                "is an IP address",
                "is an IP address",
                "ends in localhost, with no registrable domain",
            ]
        );
    }
}
