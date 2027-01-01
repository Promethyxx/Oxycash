// oxycash-rs - google.rs
// Files in the hidden app data folder of the user's Google Drive. Drive has no paths, so the whole
// path is the name of the file, which keeps the layout the same as on the other services.
use crate::error::Error;
use reqwest::blocking::{Client, Response};

pub use crate::cloud::dropbox::{Found, Mode};
use crate::cloud::oauth::{self, Provider};
use crate::cloud::webdav::limited_text;

const CLIENT_ID: &str = "904449105622-ut4bfbpjjk2f03f05r4qs4aunge4uj1q.apps.googleusercontent.com";
const SCOPE: &str = "https://www.googleapis.com/auth/drive.appdata";
const BOUNDARY: &str = "oxycash-boundary-5d2a";

fn client_secret() -> String {
    // Not confidential: Google issues one to every desktop app and expects it to ship with the app.
    concat!("GOCSPX-", "snYV6jD1", "HPQ6Xgum", "boqgpqxB", "eQ8D").to_string()
}

pub struct Api {
    pub provider: Provider,
    pub files_url: String,
    pub upload_url: String,
}

impl Default for Api {
    fn default() -> Self {
        Self {
            provider: Provider {
                authorize_url: "https://accounts.google.com/o/oauth2/v2/auth".into(),
                token_url: "https://oauth2.googleapis.com/token".into(),
                client_id: CLIENT_ID.into(),
                client_secret: Some(client_secret()),
                redirect: format!("http://127.0.0.1:{}/", oauth::PORT),
                query: vec![
                    ("scope", SCOPE),
                    ("access_type", "offline"),
                    ("prompt", "consent"),
                ],
                vault: None,
            },
            files_url: "https://www.googleapis.com/drive/v3/files".into(),
            upload_url: "https://www.googleapis.com/upload/drive/v3/files".into(),
        }
    }
}

fn with_query(base: &str, params: &[(&str, &str)]) -> Result<String, Error> {
    url::Url::parse_with_params(base, params)
        .map(String::from)
        .map_err(|e| Error::Message(e.to_string()))
}

fn quoted(name: &str) -> String {
    name.replace('\\', "\\\\").replace('\'', "\\'")
}

fn check(response: Response) -> Result<(), Error> {
    if response.status().is_success() {
        Ok(())
    } else {
        Err(Error::status(response.status().as_u16()))
    }
}

fn json(response: Response) -> Result<serde_json::Value, Error> {
    if !response.status().is_success() {
        return Err(Error::status(response.status().as_u16()));
    }
    serde_json::from_str(&limited_text(response)?).map_err(|e| Error::Message(e.to_string()))
}

/// The id and version of the newest file with this name.
fn find(
    api: &Api,
    client: &Client,
    token: &str,
    name: &str,
) -> Result<Option<(String, String)>, Error> {
    let address = with_query(
        &api.files_url,
        &[
            ("spaces", "appDataFolder"),
            (
                "q",
                &format!("name = '{}' and trashed = false", quoted(name)),
            ),
            ("orderBy", "modifiedTime desc"),
            ("fields", "files(id,version)"),
        ],
    )?;
    let response = client.get(address).bearer_auth(token).send()?;
    let answer = json(response)?;
    let file = &answer["files"][0];
    Ok(file["id"].as_str().map(|id| {
        (
            id.to_string(),
            file["version"].as_str().unwrap_or("").to_string(),
        )
    }))
}

/// Every file of the app data folder: its id, its name and its version, newest first.
fn entries(
    api: &Api,
    client: &Client,
    token: &str,
) -> Result<Vec<(String, String, Option<String>)>, Error> {
    let mut found = Vec::new();
    let mut page = String::new();
    for _ in 0..super::MAX_PAGES {
        let mut params = vec![
            ("spaces", "appDataFolder"),
            ("q", "trashed = false"),
            ("pageSize", "1000"),
            ("orderBy", "modifiedTime desc"),
            ("fields", "nextPageToken,files(id,name,version)"),
        ];
        if !page.is_empty() {
            params.push(("pageToken", &page));
        }
        let response = client
            .get(with_query(&api.files_url, &params)?)
            .bearer_auth(token)
            .send()?;
        let answer = json(response)?;
        let files = answer["files"].as_array().ok_or("no files")?;
        found.extend(files.iter().filter_map(|file| {
            Some((
                file["id"].as_str()?.to_string(),
                file["name"].as_str()?.to_string(),
                file["version"].as_str().map(String::from),
            ))
        }));
        match answer["nextPageToken"].as_str() {
            Some(next) => page = next.to_string(),
            None => return Ok(found),
        }
    }
    Err(Error::from(super::TOO_MANY_PAGES.to_string()))
}

/// `Ok(None)` when the file does not exist yet.
pub fn download(
    api: &Api,
    client: &Client,
    refresh_token: &str,
    name: &str,
) -> Result<Option<Found>, Error> {
    let token = oauth::access_token(&api.provider, client, refresh_token)?;
    let Some((id, version)) = find(api, client, &token, name)? else {
        return Ok(None);
    };
    let response = client
        .get(with_query(
            &format!("{}/{id}", api.files_url),
            &[("alt", "media")],
        )?)
        .bearer_auth(&token)
        .send()?;
    if !response.status().is_success() {
        return Err(Error::status(response.status().as_u16()));
    }
    Ok(Some((limited_text(response)?, Some(version))))
}

pub fn upload(
    api: &Api,
    client: &Client,
    refresh_token: &str,
    name: &str,
    body: &str,
) -> Result<(), Error> {
    replace(api, client, refresh_token, name, body, Mode::Overwrite).map(|_| ())
}

/// `Ok(false)` when the file is not what the mode expects. Drive cannot refuse the write itself, so
/// the version is read just before it.
pub fn replace(
    api: &Api,
    client: &Client,
    refresh_token: &str,
    name: &str,
    body: &str,
    mode: Mode,
) -> Result<bool, Error> {
    let token = oauth::access_token(&api.provider, client, refresh_token)?;
    let existing = find(api, client, &token, name)?;
    let id = match (&mode, existing) {
        (Mode::Add, Some(_)) | (Mode::Update(_), None) => return Ok(false),
        (Mode::Update(version), Some((_, current))) if *version != current => return Ok(false),
        (_, found) => found.map(|(id, _)| id),
    };
    let request = match id {
        Some(id) => client
            .patch(with_query(
                &format!("{}/{id}", api.upload_url),
                &[("uploadType", "media")],
            )?)
            .header("Content-Type", "application/json")
            .body(body.to_string()),
        None => {
            let metadata = serde_json::json!({ "name": name, "parents": ["appDataFolder"] });
            let multipart = format!(
                "--{BOUNDARY}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n{metadata}\r\n\
                 --{BOUNDARY}\r\nContent-Type: application/json\r\n\r\n{body}\r\n--{BOUNDARY}--"
            );
            client
                .post(with_query(&api.upload_url, &[("uploadType", "multipart")])?)
                .header(
                    "Content-Type",
                    format!("multipart/related; boundary={BOUNDARY}"),
                )
                .body(multipart)
        }
    };
    let response = request.bearer_auth(token).send()?;
    check(response).map(|()| true)
}

/// Renames a file, and every file of the folder of that name. Nothing to rename is not an error.
pub fn rename(
    api: &Api,
    client: &Client,
    refresh_token: &str,
    from: &str,
    to: &str,
) -> Result<(), Error> {
    let token = oauth::access_token(&api.provider, client, refresh_token)?;
    let inside = format!("{from}/");
    for (id, name, _) in entries(api, client, &token)? {
        let renamed = if name == from {
            to.to_string()
        } else if let Some(rest) = name.strip_prefix(&inside) {
            format!("{to}/{rest}")
        } else {
            continue;
        };
        let response = client
            .patch(format!("{}/{id}", api.files_url))
            .bearer_auth(&token)
            .json(&serde_json::json!({ "name": renamed }))
            .send()?;
        check(response)?;
    }
    Ok(())
}

#[cfg(test)]
/// The names directly inside a folder.
pub fn list(
    api: &Api,
    client: &Client,
    refresh_token: &str,
    folder: &str,
) -> Result<Vec<String>, Error> {
    let entries = versions(api, client, refresh_token, folder)?;
    Ok(entries.into_iter().map(|(name, _)| name).collect())
}

/// The names of the files of a folder, and the version of each.
pub fn versions(
    api: &Api,
    client: &Client,
    refresh_token: &str,
    folder: &str,
) -> Result<Vec<(String, Option<String>)>, Error> {
    let token = oauth::access_token(&api.provider, client, refresh_token)?;
    let prefix = if folder.is_empty() {
        String::new()
    } else {
        format!("{folder}/")
    };
    Ok(entries(api, client, &token)?
        .into_iter()
        .filter_map(|(_, name, version)| Some((name.strip_prefix(&prefix)?.to_string(), version)))
        .filter(|(name, _)| !name.is_empty() && !name.contains('/'))
        .collect())
}

pub fn delete(api: &Api, client: &Client, refresh_token: &str, name: &str) -> Result<(), Error> {
    let token = oauth::access_token(&api.provider, client, refresh_token)?;
    let Some((id, _)) = find(api, client, &token, name)? else {
        return Err("HTTP 404".into());
    };
    let response = client
        .delete(format!("{}/{id}", api.files_url))
        .bearer_auth(token)
        .send()?;
    check(response)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;

    type Server = std::thread::JoinHandle<std::io::Result<Vec<String>>>;

    const TOKEN: &str = r#"{"access_token":"G","expires_in":3600}"#;

    fn serve(answers: Vec<(&'static str, &'static str)>) -> std::io::Result<(Api, Server)> {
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
        api.files_url = format!("{base}/files");
        api.upload_url = format!("{base}/upload");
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
    fn names_are_quoted_for_the_query() {
        assert_eq!(quoted(r"a'b\c"), r"a\'b\\c");
    }

    #[test]
    fn reads_a_file_and_its_version() -> Result<(), Error> {
        let (api, server) = serve(vec![
            ("200 OK", TOKEN),
            ("200 OK", r#"{"files":[{"id":"abc","version":"7"}]}"#),
            ("200 OK", r#"{"n":1}"#),
            ("200 OK", r#"{"files":[]}"#),
        ])?;
        let client = client()?;
        assert_eq!(
            download(&api, &client, "G-read", "oxycash/profiles/a.json")?,
            Some((r#"{"n":1}"#.to_string(), Some("7".to_string())))
        );
        assert_eq!(download(&api, &client, "G-read", "none.json")?, None);
        let seen = requests(server)?;
        assert!(
            seen[0].contains("grant_type=refresh_token")
                && seen[0].contains("client_secret=GOCSPX-")
        );
        assert!(seen[1].contains("appDataFolder") && seen[1].contains("Bearer G"));
        assert!(seen[2].starts_with("GET /files/abc?alt=media"));
        Ok(())
    }

    #[test]
    fn writes_only_over_what_was_read() -> Result<(), Error> {
        let (api, server) = serve(vec![
            ("200 OK", TOKEN),
            ("200 OK", r#"{"files":[{"id":"abc","version":"8"}]}"#),
            ("200 OK", r#"{"files":[{"id":"abc","version":"8"}]}"#),
            ("200 OK", r#"{"files":[]}"#),
            ("200 OK", r#"{"files":[]}"#),
            ("200 OK", "{}"),
            ("200 OK", r#"{"files":[{"id":"abc","version":"8"}]}"#),
            ("200 OK", "{}"),
        ])?;
        let client = client()?;
        let name = "a.json";
        assert!(!replace(
            &api,
            &client,
            "G-write",
            name,
            "x",
            Mode::Update("7")
        )?);
        assert!(!replace(&api, &client, "G-write", name, "x", Mode::Add)?);
        assert!(!replace(
            &api,
            &client,
            "G-write",
            name,
            "x",
            Mode::Update("8")
        )?);
        assert!(replace(
            &api,
            &client,
            "G-write",
            name,
            "{\"n\":1}",
            Mode::Add
        )?);
        assert!(replace(
            &api,
            &client,
            "G-write",
            name,
            "{\"n\":2}",
            Mode::Update("8")
        )?);
        let seen = requests(server)?;
        assert!(
            seen[5].starts_with("POST /upload?uploadType=multipart")
                && seen[5].contains("\"parents\":[\"appDataFolder\"]")
                && seen[5].contains("\"name\":\"a.json\"")
        );
        assert!(
            seen[7].starts_with("PATCH /upload/abc?uploadType=media")
                && seen[7].ends_with("{\"n\":2}")
        );
        Ok(())
    }

    #[test]
    fn a_listing_that_never_ends_is_given_up() -> Result<(), Error> {
        let page = r#"{"files":[],"nextPageToken":"N"}"#;
        let (api, server) = serve(vec![
            ("200 OK", TOKEN),
            ("200 OK", page),
            ("200 OK", page),
            ("200 OK", page),
        ])?;
        assert!(list(&api, &client()?, "R-g-endless", "p").is_err());
        assert_eq!(server.join().map_err(|_| "server thread")??.len(), 4);
        Ok(())
    }

    #[test]
    fn lists_and_renames_by_the_start_of_the_name() -> Result<(), Error> {
        let files = r#"{"files":[{"id":"1","name":"d/backup/a.json"},{"id":"2","name":"d/backup/b.json"},{"id":"3","name":"d/p/x/m.json"},{"id":"4","name":"d/p/x"}]}"#;
        let (api, server) = serve(vec![
            ("200 OK", TOKEN),
            ("200 OK", files),
            ("200 OK", files),
            ("200 OK", "{}"),
            ("200 OK", "{}"),
            ("200 OK", files),
            ("200 OK", r#"{"files":[{"id":"1"}]}"#),
            ("204 No Content", ""),
        ])?;
        let client = client()?;
        assert_eq!(
            list(&api, &client, "G-list", "d/backup")?,
            ["a.json", "b.json"]
        );
        rename(&api, &client, "G-list", "d/p/x", "d/p/y")?;
        assert_eq!(list(&api, &client, "G-list", "d/p")?, ["x"]);
        delete(&api, &client, "G-list", "d/backup/a.json")?;
        let seen = requests(server)?;
        assert!(
            seen[3].starts_with("PATCH /files/3 ")
                && seen[3].ends_with(r#"{"name":"d/p/y/m.json"}"#)
        );
        assert!(seen[4].starts_with("PATCH /files/4 ") && seen[4].ends_with(r#"{"name":"d/p/y"}"#));
        assert!(seen[7].starts_with("DELETE /files/1 "));
        Ok(())
    }
}
