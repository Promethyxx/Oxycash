// oxycash-rs - dropbox.rs
// Files in the user's Dropbox. Names are relative to its root, so that shared folders are reachable.
use crate::error::Error;
use reqwest::blocking::{Client, Response};

use crate::cloud::oauth::{self, PORT, Provider};
use crate::cloud::webdav::limited_text;

const APP_KEY: &str = "99lsep38ihwb6g7";

pub struct Api {
    pub provider: Provider,
    pub rpc_url: String,
    pub content_url: String,
}

impl Default for Api {
    fn default() -> Self {
        Self {
            provider: Provider {
                authorize_url: "https://www.dropbox.com/oauth2/authorize".into(),
                token_url: "https://api.dropboxapi.com/oauth2/token".into(),
                client_id: APP_KEY.into(),
                client_secret: None,
                redirect: format!("http://localhost:{PORT}/"),
                query: vec![("token_access_type", "offline")],
                vault: None,
            },
            rpc_url: "https://api.dropboxapi.com/2/files".into(),
            content_url: "https://content.dropboxapi.com/2/files".into(),
        }
    }
}

/// HTTP headers are ASCII: everything else is sent as a JSON `\u` escape.
fn header_argument(value: &serde_json::Value) -> String {
    let mut out = String::new();
    for c in value.to_string().chars() {
        if c.is_ascii() && c != '\u{7f}' {
            out.push(c);
        } else {
            for unit in c.encode_utf16(&mut [0; 2]) {
                out.push_str(&format!("\\u{unit:04x}"));
            }
        }
    }
    out
}

fn check(response: Response) -> Result<(), Error> {
    if response.status().is_success() {
        Ok(())
    } else {
        Err(Error::status(response.status().as_u16()))
    }
}

/// A file and the revision the server gave it.
pub type Found = (String, Option<String>);

/// What the file must be for an upload to replace it.
pub enum Mode<'a> {
    Overwrite,
    Add,
    Update(&'a str),
}

/// `Ok(None)` when the file does not exist yet.
pub fn download(
    api: &Api,
    client: &Client,
    refresh_token: &str,
    name: &str,
) -> Result<Option<Found>, Error> {
    let token = oauth::access_token(&api.provider, client, refresh_token)?;
    let argument = serde_json::json!({ "path": format!("/{name}") });
    let response = client
        .post(format!("{}/download", api.content_url))
        .bearer_auth(token)
        .header("Dropbox-API-Arg", header_argument(&argument))
        .send()?;
    let status = response.status();
    let revision = response
        .headers()
        .get("Dropbox-API-Result")
        .and_then(|h| serde_json::from_slice::<serde_json::Value>(h.as_bytes()).ok())
        .and_then(|v| Some(v.get("rev")?.as_str()?.to_string()));
    let text = limited_text(response)?;
    if status.is_success() {
        Ok(Some((text, revision)))
    } else if status.as_u16() == 409 && text.contains("not_found") {
        Ok(None)
    } else {
        Err(Error::status(status.as_u16()))
    }
}

pub fn upload(
    api: &Api,
    client: &Client,
    refresh_token: &str,
    name: &str,
    body: &str,
) -> Result<(), Error> {
    check(send(
        api,
        client,
        refresh_token,
        name,
        body,
        Mode::Overwrite,
    )?)
}

/// `Ok(false)` when the file changed since it was read.
pub fn replace(
    api: &Api,
    client: &Client,
    refresh_token: &str,
    name: &str,
    body: &str,
    mode: Mode,
) -> Result<bool, Error> {
    let response = send(api, client, refresh_token, name, body, mode)?;
    if response.status().as_u16() == 409 {
        return Ok(false);
    }
    check(response).map(|()| true)
}

fn send(
    api: &Api,
    client: &Client,
    refresh_token: &str,
    name: &str,
    body: &str,
    mode: Mode,
) -> Result<Response, Error> {
    let token = oauth::access_token(&api.provider, client, refresh_token)?;
    let mode = match mode {
        Mode::Overwrite => serde_json::json!("overwrite"),
        Mode::Add => serde_json::json!("add"),
        Mode::Update(rev) => serde_json::json!({ ".tag": "update", "update": rev }),
    };
    let argument = serde_json::json!({ "path": format!("/{name}"), "mode": mode, "mute": true });
    client
        .post(format!("{}/upload", api.content_url))
        .bearer_auth(token)
        .header("Dropbox-API-Arg", header_argument(&argument))
        .header("Content-Type", "application/octet-stream")
        .body(body.to_string())
        .send()
        .map_err(|e| Error::Message(e.to_string()))
}

pub fn rename(
    api: &Api,
    client: &Client,
    refresh_token: &str,
    from: &str,
    to: &str,
) -> Result<(), Error> {
    let token = oauth::access_token(&api.provider, client, refresh_token)?;
    let response = client
        .post(format!("{}/move_v2", api.rpc_url))
        .bearer_auth(token)
        .json(&serde_json::json!({
            "from_path": format!("/{from}"),
            "to_path": format!("/{to}"),
        }))
        .send()?;
    check(response)
}

/// Like `rename`, but a missing source or an existing destination is not an error.
pub fn adopt(
    api: &Api,
    client: &Client,
    refresh_token: &str,
    from: &str,
    to: &str,
) -> Result<(), Error> {
    let token = oauth::access_token(&api.provider, client, refresh_token)?;
    let response = client
        .post(format!("{}/move_v2", api.rpc_url))
        .bearer_auth(token)
        .json(&serde_json::json!({
            "from_path": format!("/{from}"),
            "to_path": format!("/{to}"),
        }))
        .send()?;
    let status = response.status();
    let text = limited_text(response)?;
    let settled =
        status.as_u16() == 409 && ["not_found", "conflict"].iter().any(|s| text.contains(s));
    if status.is_success() || settled {
        Ok(())
    } else {
        Err(Error::status(status.as_u16()))
    }
}

#[cfg(test)]
pub fn list(
    api: &Api,
    client: &Client,
    refresh_token: &str,
    folder: &str,
) -> Result<Vec<String>, Error> {
    let entries = versions(api, client, refresh_token, folder)?;
    Ok(entries.into_iter().map(|(name, _)| name).collect())
}

/// The names of a folder, and the revision of each file.
pub fn versions(
    api: &Api,
    client: &Client,
    refresh_token: &str,
    folder: &str,
) -> Result<Vec<(String, Option<String>)>, Error> {
    let token = oauth::access_token(&api.provider, client, refresh_token)?;
    let mut url = format!("{}/list_folder", api.rpc_url);
    let mut argument = serde_json::json!({ "path": format!("/{folder}") });
    let mut names = Vec::new();
    for _ in 0..super::MAX_PAGES {
        let response = client
            .post(&url)
            .bearer_auth(&token)
            .json(&argument)
            .send()?;
        let status = response.status();
        if !status.is_success() {
            return Err(Error::status(status.as_u16()));
        }
        let page: serde_json::Value = serde_json::from_str(&limited_text(response)?)?;
        let entries = page["entries"].as_array().ok_or("no entries")?;
        names.extend(entries.iter().filter_map(|entry| {
            let revision = entry["rev"].as_str().map(String::from);
            Some((entry["name"].as_str()?.to_string(), revision))
        }));
        if page["has_more"] != true {
            return Ok(names);
        }
        url = format!("{}/list_folder/continue", api.rpc_url);
        argument = serde_json::json!({ "cursor": page["cursor"] });
    }
    Err(Error::from(super::TOO_MANY_PAGES.to_string()))
}

pub fn delete(api: &Api, client: &Client, refresh_token: &str, name: &str) -> Result<(), Error> {
    let token = oauth::access_token(&api.provider, client, refresh_token)?;
    let response = client
        .post(format!("{}/delete_v2", api.rpc_url))
        .bearer_auth(token)
        .json(&serde_json::json!({ "path": format!("/{name}") }))
        .send()?;
    check(response)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;

    type Server = std::thread::JoinHandle<std::io::Result<Vec<String>>>;

    pub fn serve(answers: Vec<(&'static str, &'static str)>) -> std::io::Result<(Api, Server)> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let base = format!("http://{}", listener.local_addr()?);
        let server = std::thread::spawn(move || {
            let mut requests = Vec::new();
            for (status, body) in answers {
                let mut reader = BufReader::new(listener.accept()?.0);
                let mut head = String::new();
                let mut length = 0;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line)?;
                    if let Some(v) = line.to_lowercase().strip_prefix("content-length:") {
                        length = v.trim().parse().unwrap_or(0);
                    }
                    if line.len() <= 2 {
                        break;
                    }
                    head.push_str(&line);
                }
                let mut sent = vec![0; length];
                reader.read_exact(&mut sent)?;
                requests.push(format!("{head}{}", String::from_utf8_lossy(&sent)));
                write!(
                    reader.get_mut(),
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )?;
            }
            Ok(requests)
        });
        let mut api = Api::default();
        api.provider.token_url = format!("{base}/token");
        api.rpc_url = format!("{base}/rpc");
        api.content_url = format!("{base}/content");
        Ok((api, server))
    }

    #[test]
    fn header_stays_ascii() {
        let argument = header_argument(&serde_json::json!({ "path": "/épargne😀" }));
        assert_eq!(argument, r#"{"path":"/\u00e9pargne\ud83d\ude00"}"#);
    }

    #[test]
    fn lists_a_folder_page_by_page() -> Result<(), Error> {
        let (api, server) = serve(vec![
            ("200 OK", r#"{"access_token":"A","expires_in":14400}"#),
            (
                "200 OK",
                r#"{"entries":[{"name":"a.json"}],"cursor":"C","has_more":true}"#,
            ),
            (
                "200 OK",
                r#"{"entries":[{"name":"b.json"}],"cursor":"D","has_more":false}"#,
            ),
        ])?;
        let client = Client::builder().no_proxy().build()?;
        assert_eq!(
            list(&api, &client, "R-list", "backup")?,
            ["a.json", "b.json"]
        );
        let seen = server.join().map_err(|_| "server thread")??;
        assert!(seen[1].starts_with("POST /rpc/list_folder"));
        assert!(seen[2].starts_with("POST /rpc/list_folder/continue"));
        Ok(())
    }

    #[test]
    fn a_listing_that_never_ends_is_given_up() -> Result<(), Error> {
        let page = r#"{"entries":[],"cursor":"C","has_more":true}"#;
        let (api, server) = serve(vec![
            ("200 OK", r#"{"access_token":"A","expires_in":14400}"#),
            ("200 OK", page),
            ("200 OK", page),
            ("200 OK", page),
        ])?;
        let client = Client::builder().no_proxy().build()?;
        assert!(list(&api, &client, "R-endless", "backup").is_err());
        assert_eq!(server.join().map_err(|_| "server thread")??.len(), 4);
        Ok(())
    }

    #[test]
    fn reads_writes_and_deletes_files() -> Result<(), Error> {
        let (api, server) = serve(vec![
            ("200 OK", r#"{"access_token":"A","expires_in":14400}"#),
            ("409 Conflict", r#"{"error_summary":"path/not_found/"}"#),
            ("200 OK", "{}"),
            ("200 OK", "{}"),
            ("500 Internal Server Error", ""),
        ])?;
        let client = Client::builder().no_proxy().build()?;
        assert_eq!(download(&api, &client, "R-files", "a.json")?, None);
        upload(&api, &client, "R-files", "a.json", "{\"n\":1}")?;
        delete(&api, &client, "R-files", "a.json")?;
        assert!(download(&api, &client, "R-files", "a.json").is_err());
        let seen = server.join().map_err(|_| "server thread")??;
        assert!(seen[0].starts_with("POST /token") && seen[0].contains("refresh_token=R-files"));
        assert!(seen[1].starts_with("POST /content/download"));
        assert!(seen[2].starts_with("POST /content/upload") && seen[2].ends_with("{\"n\":1}"));
        assert!(seen[3].starts_with("POST /rpc/delete_v2"));
        Ok(())
    }
}
