//! Gets past a protected deploy with the header the person kept for it
//! (`test_environments`). The header never goes in the page, where the
//! app's own code, the agent or a redirect would carry it on: DCC itself
//! asks the deploy with it and hands the page only the site's own cookie.

use std::time::Duration;

use reqwest::header::{HeaderName, HeaderValue, COOKIE, LOCATION, SET_COOKIE};
use reqwest::redirect::Policy;
use serde::{Deserialize, Serialize};
use url::Url;

const HOP_WAIT: Duration = Duration::from_secs(20);
const MAX_HOPS: usize = 8;
const MAX_COOKIES: usize = 40;
/// Vercel keeps the visitor in only when it is asked to.
const VERCEL: &str = "x-vercel-protection-bypass";
const VERCEL_COOKIE: &str = "x-vercel-set-bypass-cookie";

/// A cookie the deploy set, for its own host only.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PassCookie {
    pub name: String,
    pub value: String,
    pub host: String,
    pub path: String,
    pub secure: bool,
    pub http_only: bool,
    /// 0 none, 1 lax, 2 strict, -1 not said.
    pub same_site: i64,
    pub expires: Option<i64>,
}

impl std::fmt::Debug for PassCookie {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "PassCookie({} at {})", self.name, self.host)
    }
}

/// Whether `other` is an address the same service gave beside `own`:
/// `loja-git-main.vercel.app` for `loja-a1b2.vercel.app`. It is only asked
/// of where the deploy itself sent the page, never of any address.
pub fn beside(own: &str, other: &str) -> bool {
    let rest = |origin: &str| {
        let url = Url::parse(origin).ok()?;
        let Some(url::Host::Domain(host)) = url.host() else {
            return None;
        };
        let (_, rest) = host.split_once('.')?;
        (url.scheme() == "https" && url.port().is_none() && rest.contains('.'))
            .then(|| rest.to_string())
    };
    matches!((rest(own), rest(other)), (Some(own), Some(other)) if own == other)
}

fn cookie(line: &str, host: &str, now: i64) -> Option<PassCookie> {
    let mut parts = line.split(';');
    let (name, value) = parts.next()?.split_once('=')?;
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    let mut cookie = PassCookie {
        name: name.to_string(),
        value: value.trim().to_string(),
        host: host.to_string(),
        path: "/".to_string(),
        secure: false,
        http_only: false,
        same_site: -1,
        expires: None,
    };
    let mut age = None;
    for part in parts {
        let (key, value) = part.split_once('=').unwrap_or((part, ""));
        let value = value.trim();
        match key.trim().to_ascii_lowercase().as_str() {
            "path" if value.starts_with('/') => cookie.path = value.to_string(),
            "secure" => cookie.secure = true,
            "httponly" => cookie.http_only = true,
            "samesite" => {
                cookie.same_site = match value.to_ascii_lowercase().as_str() {
                    "none" => 0,
                    "lax" => 1,
                    "strict" => 2,
                    _ => -1,
                }
            }
            "max-age" => age = value.parse::<i64>().ok(),
            "expires" => {
                cookie.expires = chrono::DateTime::parse_from_rfc2822(value)
                    .ok()
                    .map(|at| at.timestamp())
            }
            _ => {}
        }
    }
    if let Some(age) = age {
        cookie.expires = Some(now.saturating_add(age));
    }
    Some(cookie)
}

/// Asks `address` with the header, following the deploy to its own other
/// addresses, and gives back the cookies that keep a visitor in.
pub async fn pass(address: &str, header: (&str, &str)) -> Result<Vec<PassCookie>, String> {
    let client = reqwest::Client::builder()
        .redirect(Policy::none())
        .timeout(HOP_WAIT)
        .build()
        .map_err(|_| "the deploy could not be asked".to_string())?;
    let name = HeaderName::from_bytes(header.0.as_bytes()).map_err(|_| "the header is invalid")?;
    let mut value = HeaderValue::from_str(header.1).map_err(|_| "the header is invalid")?;
    value.set_sensitive(true);
    let mut url = Url::parse(address).map_err(|_| "the deploy's address is invalid")?;
    let own = url.origin().ascii_serialization();
    let mut kept: Vec<PassCookie> = Vec::new();
    for _ in 0..MAX_HOPS {
        let host = url.host_str().unwrap_or_default().to_string();
        let now = chrono::Utc::now().timestamp();
        let mut request = client.get(url.clone()).header(name.clone(), value.clone());
        if name.as_str() == VERCEL {
            request = request.header(VERCEL_COOKIE, "true");
        }
        let jar = kept
            .iter()
            .filter(|one| one.host == host && url.path().starts_with(&one.path))
            .map(|one| format!("{}={}", one.name, one.value))
            .collect::<Vec<_>>()
            .join("; ");
        if let Ok(mut jar) = HeaderValue::from_str(&jar) {
            if !jar.is_empty() {
                jar.set_sensitive(true);
                request = request.header(COOKIE, jar);
            }
        }
        // Never reqwest's own words: they may quote the address's secrets.
        let answer = request
            .send()
            .await
            .map_err(|_| format!("{host} did not answer DCC"))?;
        for line in answer.headers().get_all(SET_COOKIE) {
            let Some(new) = line.to_str().ok().and_then(|line| cookie(line, &host, now)) else {
                continue;
            };
            kept.retain(|one| (&one.name, &one.host, &one.path) != (&new.name, &new.host, &new.path));
            if new.expires.is_none_or(|at| at > now) && kept.len() < MAX_COOKIES {
                kept.push(new);
            }
        }
        let status = answer.status();
        if status.is_redirection() {
            let next = answer
                .headers()
                .get(LOCATION)
                .and_then(|to| to.to_str().ok())
                .and_then(|to| url.join(to).ok());
            let Some(next) = next else { break };
            let origin = next.origin().ascii_serialization();
            // The header goes to the deploy and nowhere else.
            if origin != own && !beside(&own, &origin) {
                break;
            }
            url = next;
            continue;
        }
        if matches!(status.as_u16(), 401 | 403 | 407) {
            return Err(format!("{host} did not take the access header ({})", status.as_u16()));
        }
        break;
    }
    Ok(kept)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    #[test]
    fn only_the_same_services_address_is_beside_a_deploy() {
        let own = "https://loja-a1.vercel.app";
        assert!(beside(own, "https://loja-git-main.vercel.app"));
        for other in [
            "https://vercel.com",
            "https://vercel.app",
            "https://a.b.vercel.app",
            "http://loja-git-main.vercel.app",
            "https://loja-git-main.vercel.app:8443",
            "https://vercel.app.evil.test",
            "https://127.0.0.1",
        ] {
            assert!(!beside(own, other), "{other}");
        }
        assert!(!beside("https://loja.test", "https://evil.test"));
        assert!(!beside("http://localhost:3000", "http://localhost:4000"));
    }

    #[test]
    fn a_cookie_stays_on_the_host_that_set_it() {
        let line = "_pass=a=b; Domain=.vercel.app; Path=/; Max-Age=60; Secure; HttpOnly; SameSite=None";
        let read = cookie(line, "loja.vercel.app", 100).unwrap();
        assert_eq!((read.value.as_str(), read.host.as_str()), ("a=b", "loja.vercel.app"));
        assert!(read.secure && read.http_only);
        assert_eq!((read.same_site, read.expires), (0, Some(160)));
        let dated = cookie("a=1; Expires=Wed, 21 Oct 2015 07:28:00 GMT", "x.test", 0).unwrap();
        assert_eq!(dated.expires, Some(1_445_412_480));
        assert!(!format!("{read:?}").contains("a=b"));
        assert!(cookie("nothing", "x.test", 0).is_none());
    }

    /// Answers each request with the next of `answers`; gives back what came.
    fn deploy(answers: Vec<String>) -> (u16, std::thread::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let served = std::thread::spawn(move || {
            let mut seen = Vec::new();
            for answer in answers {
                let (mut stream, _) = listener.accept().unwrap();
                let mut asked = String::new();
                for line in BufReader::new(stream.try_clone().unwrap()).lines() {
                    let line = line.unwrap();
                    if line.is_empty() {
                        break;
                    }
                    asked.push_str(&line.to_ascii_lowercase());
                    asked.push('\n');
                }
                seen.push(asked);
                let whole = format!("HTTP/1.1 {answer}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                stream.write_all(whole.as_bytes()).unwrap();
            }
            seen
        });
        (port, served)
    }

    #[tokio::test]
    async fn the_header_becomes_the_sites_cookie_and_goes_nowhere_else() {
        let (other, _kept) = deploy(vec!["200 OK".into()]);
        let (port, served) = deploy(vec![
            "307 Temporary Redirect\r\nLocation: /\r\nSet-Cookie: _in=1; Path=/; HttpOnly".into(),
            format!("302 Found\r\nLocation: http://127.0.0.1:{other}/login"),
        ]);
        let kept = pass(&format!("http://127.0.0.1:{port}/"), (VERCEL, "s3cret")).await.unwrap();
        assert_eq!(kept.len(), 1);
        assert_eq!((kept[0].name.as_str(), kept[0].value.as_str()), ("_in", "1"));
        let seen = served.join().unwrap();
        assert!(seen[0].contains("x-vercel-protection-bypass: s3cret"));
        assert!(seen[0].contains("x-vercel-set-bypass-cookie: true"));
        assert!(seen[1].contains("cookie: _in=1"));
        // The other address was never asked: its answer is still waiting.
        assert!(!_kept.is_finished());

        let (port, _) = deploy(vec!["403 Forbidden".into()]);
        let refused = pass(&format!("http://127.0.0.1:{port}/"), ("x-key", "s3cret")).await;
        let refused = refused.unwrap_err();
        assert!(refused.contains("403") && !refused.contains("s3cret"), "{refused}");
    }
}
