// oxycash-rs - nextcloud.rs
// Nextcloud "Login flow v2": the browser signs in, the app receives its own password.
use crate::error::Error;
use reqwest::StatusCode;
use reqwest::blocking::Client;
use serde::Deserialize;
use url::Url;

use crate::cloud::webdav::{limited_text, plain_http, same_origin};

const USER_AGENT: &str = "Oxycash";

#[derive(Debug, Deserialize)]
pub struct Poll {
    pub token: String,
    pub endpoint: String,
}

#[derive(Debug, Deserialize)]
pub struct Login {
    pub poll: Poll,
    pub login: String,
}

#[derive(Debug, Deserialize)]
pub struct Credentials {
    pub server: String,
    #[serde(rename = "loginName")]
    pub login_name: String,
    #[serde(rename = "appPassword")]
    pub app_password: String,
}

fn web_url(raw: &str) -> Option<Url> {
    Url::parse(raw)
        .ok()
        .filter(|u| matches!(u.scheme(), "http" | "https") && u.host_str().is_some())
        .filter(|u| !plain_http(u.as_str()))
}

pub fn normalize_server(input: &str) -> Option<String> {
    let input = input.trim();
    if input.is_empty() {
        return None;
    }
    let full = if input.contains("://") {
        input.to_string()
    } else {
        format!("https://{input}")
    };
    let url = web_url(&full)?;
    let base = url
        .as_str()
        .split("/index.php")
        .next()?
        .split("/remote.php")
        .next()?;
    Some(base.trim_end_matches('/').to_string())
}

/// WebDAV address of the user's files.
pub fn files_url(server: &str, user: &str) -> Option<String> {
    let mut url = web_url(server)?;
    url.path_segments_mut()
        .ok()?
        .pop_if_empty()
        .extend(["remote.php", "dav", "files", user, ""]);
    Some(url.to_string())
}

/// Server of an existing Nextcloud WebDAV address, to prefill the form.
pub fn server_of(dav_url: &str) -> Option<&str> {
    dav_url
        .trim()
        .split_once("/remote.php/")
        .map(|(server, _)| server)
}

pub fn start(client: &Client, server: &str) -> Result<Login, Error> {
    let resp = client
        .post(format!("{server}/index.php/login/v2"))
        .header("User-Agent", USER_AGENT)
        .send()?;
    if !resp.status().is_success() {
        return Err(Error::status(resp.status().as_u16()));
    }
    let text = limited_text(resp)?;
    let login: Login = serde_json::from_str(&text)?;
    let trusted = |url: &str| web_url(url).is_some() && same_origin(url, server);
    if !trusted(&login.login) || !trusted(&login.poll.endpoint) {
        return Err(Error::from("invalid server answer".to_string()));
    }
    Ok(login)
}

/// `None` while the user has not approved the connection in the browser yet.
pub fn poll(client: &Client, poll: &Poll) -> Result<Option<Credentials>, Error> {
    let body = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("token", &poll.token)
        .finish();
    let resp = client
        .post(&poll.endpoint)
        .header("User-Agent", USER_AGENT)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(body)
        .send()?;
    match resp.status() {
        StatusCode::NOT_FOUND => Ok(None),
        s if s.is_success() => {
            let text = limited_text(resp)?;
            serde_json::from_str(&text)
                .map(Some)
                .map_err(|e| Error::Message(e.to_string()))
        }
        s => Err(Error::status(s.as_u16())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_input_is_normalized() {
        assert_eq!(
            normalize_server(" cloud.example.com/ ").as_deref(),
            Some("https://cloud.example.com")
        );
        assert_eq!(
            normalize_server("https://x.org/nc/index.php/apps").as_deref(),
            Some("https://x.org/nc")
        );
        assert_eq!(normalize_server("ftp://x.org"), None);
        assert_eq!(normalize_server("http://x.org"), None);
        assert_eq!(normalize_server("  "), None);
    }

    #[test]
    fn files_address_is_encoded_and_gives_the_server_back() {
        let url = files_url("https://x.org/nc", "jo doe").unwrap_or_default();
        assert_eq!(url, "https://x.org/nc/remote.php/dav/files/jo%20doe/");
        assert_eq!(server_of(&url), Some("https://x.org/nc"));
        assert_eq!(server_of("https://dav.example.com/files/"), None);
    }
}
