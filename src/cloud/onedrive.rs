// oxycash-rs - onedrive.rs
// Files in the app folder of the user's OneDrive, through Microsoft Graph.
use crate::error::Error;
use reqwest::blocking::{Client, Response};

pub use crate::cloud::dropbox::{Found, Mode};
use crate::cloud::oauth::{self, PORT, Provider};
use crate::cloud::webdav::{limited_text, same_origin};
use crate::security::secrets;

const CLIENT_ID: &str = "460715fa-06e5-44d7-965f-eb1b9d3eae99";

pub struct Api {
    pub provider: Provider,
    pub root: String,
}

impl Default for Api {
    fn default() -> Self {
        Self {
            provider: Provider {
                authorize_url: "https://login.microsoftonline.com/common/oauth2/v2.0/authorize"
                    .into(),
                token_url: "https://login.microsoftonline.com/common/oauth2/v2.0/token".into(),
                client_id: CLIENT_ID.into(),
                client_secret: None,
                redirect: format!("http://localhost:{PORT}/"),
                query: vec![("scope", "Files.ReadWrite.AppFolder offline_access")],
                vault: Some(secrets::ONEDRIVE),
            },
            root: "https://graph.microsoft.com/v1.0/me/drive/special/approot".into(),
        }
    }
}

/// A path as Graph reads it after the colon: every byte but the unreserved ones is escaped.
fn encode(path: &str) -> String {
    let mut out = String::new();
    for byte in path.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' => {
                out.push(char::from(byte));
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

fn item(api: &Api, name: &str) -> String {
    format!("{}:/{}", api.root, encode(name))
}

fn check(response: Response) -> Result<(), Error> {
    if response.status().is_success() {
        Ok(())
    } else {
        Err(Error::status(response.status().as_u16()))
    }
}

fn json(response: Response) -> Result<serde_json::Value, Error> {
    serde_json::from_str(&limited_text(response)?).map_err(|e| Error::Message(e.to_string()))
}

/// `Ok(None)` when the file does not exist yet.
pub fn download(
    api: &Api,
    client: &Client,
    refresh_token: &str,
    name: &str,
) -> Result<Option<Found>, Error> {
    let token = oauth::access_token(&api.provider, client, refresh_token)?;
    let response = client.get(item(api, name)).bearer_auth(token).send()?;
    let status = response.status();
    if status.as_u16() == 404 {
        return Ok(None);
    }
    if !status.is_success() {
        return Err(Error::status(status.as_u16()));
    }
    let meta = json(response)?;
    let address = meta["@microsoft.graph.downloadUrl"]
        .as_str()
        .ok_or("no download address")?;
    let revision = meta["eTag"].as_str().map(String::from);
    let content = client.get(address).send()?;
    if !content.status().is_success() {
        return Err(Error::status(content.status().as_u16()));
    }
    Ok(Some((limited_text(content)?, revision)))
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
    if matches!(response.status().as_u16(), 409 | 412) {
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
    let behavior = match mode {
        Mode::Add => "fail",
        Mode::Overwrite | Mode::Update(_) => "replace",
    };
    let mut request = client
        .put(format!(
            "{}:/content?@microsoft.graph.conflictBehavior={behavior}",
            item(api, name)
        ))
        .bearer_auth(token)
        .header("Content-Type", "application/octet-stream")
        .body(body.to_string());
    if let Mode::Update(revision) = mode {
        request = request.header("If-Match", revision);
    }
    request.send().map_err(|e| Error::Message(e.to_string()))
}

/// Renames an item. Both names must be in the same folder.
pub fn rename(
    api: &Api,
    client: &Client,
    refresh_token: &str,
    from: &str,
    to: &str,
) -> Result<(), Error> {
    let (from_folder, _) = from.rsplit_once('/').unwrap_or(("", from));
    let (to_folder, to_name) = to.rsplit_once('/').unwrap_or(("", to));
    if from_folder != to_folder {
        return Err("different folders".into());
    }
    let token = oauth::access_token(&api.provider, client, refresh_token)?;
    let response = client
        .patch(item(api, from))
        .bearer_auth(token)
        .json(&serde_json::json!({ "name": to_name }))
        .send()?;
    check(response)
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

/// The names of a folder, and the tag of each file.
pub fn versions(
    api: &Api,
    client: &Client,
    refresh_token: &str,
    folder: &str,
) -> Result<Vec<(String, Option<String>)>, Error> {
    let token = oauth::access_token(&api.provider, client, refresh_token)?;
    let mut url = if folder.is_empty() {
        format!("{}/children?$select=name,eTag&$top=200", api.root)
    } else {
        format!("{}:/children?$select=name,eTag&$top=200", item(api, folder))
    };
    let mut names = Vec::new();
    for _ in 0..super::MAX_PAGES {
        let response = client.get(&url).bearer_auth(&token).send()?;
        let status = response.status();
        if !status.is_success() {
            return Err(Error::status(status.as_u16()));
        }
        let page = json(response)?;
        let entries = page["value"].as_array().ok_or("no entries")?;
        names.extend(entries.iter().filter_map(|entry| {
            let tag = entry["eTag"].as_str().map(String::from);
            Some((entry["name"].as_str()?.to_string(), tag))
        }));
        match page["@odata.nextLink"].as_str() {
            Some(next) if same_origin(next, &api.root) => url = next.to_string(),
            // The token must not follow a link elsewhere
            Some(_) => return Err(Error::from("invalid server answer".to_string())),
            None => return Ok(names),
        }
    }
    Err(Error::from(super::TOO_MANY_PAGES.to_string()))
}

pub fn delete(api: &Api, client: &Client, refresh_token: &str, name: &str) -> Result<(), Error> {
    let token = oauth::access_token(&api.provider, client, refresh_token)?;
    let response = client.delete(item(api, name)).bearer_auth(token).send()?;
    check(response)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;

    type Server = std::thread::JoinHandle<std::io::Result<Vec<String>>>;

    const TOKEN: &str = r#"{"access_token":"A","expires_in":3600}"#;

    fn serve(answers: Vec<(&'static str, &'static str)>) -> std::io::Result<(Api, Server)> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let base = format!("http://{}", listener.local_addr()?);
        let own = base.clone();
        let server = std::thread::spawn(move || {
            let mut requests = Vec::new();
            for (status, body) in answers {
                let body = body.replace("{base}", &own);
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
        api.provider.vault = None;
        api.root = format!("{base}/root");
        Ok((api, server))
    }

    fn client() -> Result<Client, Error> {
        Client::builder()
            .no_proxy()
            .build()
            .map_err(|e| Error::Message(e.to_string()))
    }

    fn requests(server: Server) -> Result<Vec<String>, Error> {
        server
            .join()
            .map_err(|_| "server thread")?
            .map_err(|e| Error::Message(e.to_string()))
    }

    #[test]
    fn paths_are_escaped_after_the_colon() {
        assert_eq!(
            encode("profiles/épargne 1/a#b.json"),
            "profiles/%C3%A9pargne%201/a%23b.json"
        );
    }

    #[test]
    fn reads_a_file_and_its_revision() -> Result<(), Error> {
        let (api, server) = serve(vec![
            ("200 OK", TOKEN),
            (
                "200 OK",
                r#"{"eTag":"\"E1\"","@microsoft.graph.downloadUrl":"{base}/dl"}"#,
            ),
            ("200 OK", r#"{"n":1}"#),
            ("404 Not Found", r#"{"error":{"code":"itemNotFound"}}"#),
        ])?;
        let client = client()?;
        assert_eq!(
            download(&api, &client, "R-od-read", "profiles/a.json")?,
            Some((r#"{"n":1}"#.to_string(), Some("\"E1\"".to_string())))
        );
        assert_eq!(download(&api, &client, "R-od-read", "b.json")?, None);
        let seen = requests(server)?;
        assert!(seen[0].starts_with("POST /token") && seen[0].contains("refresh_token=R-od-read"));
        assert!(seen[1].starts_with("GET /root:/profiles/a.json "));
        assert!(
            seen[2].starts_with("GET /dl ") && !seen[2].to_lowercase().contains("authorization")
        );
        assert!(seen[3].starts_with("GET /root:/b.json "));
        Ok(())
    }

    #[test]
    fn writes_only_over_what_was_read() -> Result<(), Error> {
        let (api, server) = serve(vec![
            ("200 OK", TOKEN),
            ("412 Precondition Failed", ""),
            ("409 Conflict", ""),
            ("200 OK", "{}"),
            ("200 OK", "{}"),
        ])?;
        let client = client()?;
        let name = "a.json";
        let update = Mode::Update("\"E1\"");
        assert!(!replace(&api, &client, "R-od-write", name, "x", update)?);
        assert!(!replace(&api, &client, "R-od-write", name, "x", Mode::Add)?);
        assert!(replace(
            &api,
            &client,
            "R-od-write",
            name,
            "x",
            Mode::Overwrite
        )?);
        upload(&api, &client, "R-od-write", name, "{\"n\":1}")?;
        let seen = requests(server)?;
        assert!(
            seen[1].starts_with(
                "PUT /root:/a.json:/content?@microsoft.graph.conflictBehavior=replace"
            )
        );
        assert!(seen[1].to_lowercase().contains("if-match: \"e1\""));
        assert!(seen[2].contains("conflictBehavior=fail"));
        assert!(!seen[3].to_lowercase().contains("if-match"));
        assert!(seen[4].ends_with("{\"n\":1}"));
        Ok(())
    }

    #[test]
    fn lists_a_folder_page_by_page() -> Result<(), Error> {
        let (api, server) = serve(vec![
            ("200 OK", TOKEN),
            (
                "200 OK",
                r#"{"value":[{"name":"a.json"}],"@odata.nextLink":"{base}/next"}"#,
            ),
            ("200 OK", r#"{"value":[{"name":"b.json"}]}"#),
        ])?;
        let client = client()?;
        assert_eq!(
            list(&api, &client, "R-od-list", "oxycash/backup")?,
            ["a.json", "b.json"]
        );
        let seen = requests(server)?;
        assert!(seen[1].starts_with("GET /root:/oxycash/backup:/children?$select=name"));
        assert!(seen[2].starts_with("GET /next "));
        Ok(())
    }

    #[test]
    fn a_listing_that_never_ends_is_given_up() -> Result<(), Error> {
        let page = r#"{"value":[],"@odata.nextLink":"{base}/next"}"#;
        let (api, server) = serve(vec![
            ("200 OK", TOKEN),
            ("200 OK", page),
            ("200 OK", page),
            ("200 OK", page),
        ])?;
        assert!(list(&api, &client()?, "R-od-endless", "p").is_err());
        assert_eq!(requests(server)?.len(), 4);
        Ok(())
    }

    #[test]
    fn a_next_page_elsewhere_is_not_followed() -> Result<(), Error> {
        let (api, server) = serve(vec![
            ("200 OK", TOKEN),
            (
                "200 OK",
                r#"{"value":[],"@odata.nextLink":"https://example.com/next"}"#,
            ),
        ])?;
        assert!(list(&api, &client()?, "R-od-next", "p").is_err());
        requests(server)?;
        Ok(())
    }

    #[test]
    fn renames_and_deletes() -> Result<(), Error> {
        let (api, server) = serve(vec![
            ("200 OK", TOKEN),
            ("200 OK", "{}"),
            ("204 No Content", ""),
        ])?;
        let client = client()?;
        rename(&api, &client, "R-od-move", "p/old", "p/new")?;
        assert!(rename(&api, &client, "R-od-move", "p/old", "q/new").is_err());
        delete(&api, &client, "R-od-move", "p/new")?;
        let seen = requests(server)?;
        assert!(
            seen[1].starts_with("PATCH /root:/p/old ") && seen[1].ends_with(r#"{"name":"new"}"#)
        );
        assert!(seen[2].starts_with("DELETE /root:/p/new "));
        Ok(())
    }

    #[test]
    fn keeps_the_refresh_token_the_service_issues() -> Result<(), Error> {
        let (mut api, server) = serve(vec![
            (
                "200 OK",
                r#"{"access_token":"A","expires_in":3600,"refresh_token":"R-od-new"}"#,
            ),
            ("204 No Content", ""),
            ("204 No Content", ""),
        ])?;
        api.provider.vault = Some(secrets::ONEDRIVE);
        let client = client()?;
        delete(&api, &client, "R-od-old", "a.json")?;
        assert_eq!(crate::security::renewed::latest("R-od-old"), "R-od-new");
        assert_eq!(
            secrets::load(secrets::ONEDRIVE)?,
            Some("R-od-new".to_string())
        );
        delete(&api, &client, "R-od-old", "b.json")?;
        assert_eq!(requests(server)?.len(), 3);
        Ok(())
    }
}
