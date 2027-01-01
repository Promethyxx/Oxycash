// What Dropbox, OneDrive and Google Drive have in common. Another service implements `Drive` and
// is added to `Service`.
use reqwest::blocking::Client;

use crate::cloud::dropbox::{self, Found, Mode};
use crate::cloud::oauth::Provider;
use crate::cloud::{google, onedrive};
use crate::error::Error;

pub trait Drive {
    /// How this service is signed in to.
    fn provider(&self) -> &Provider;

    /// `Ok(None)` when the file does not exist yet.
    fn download(&self, client: &Client, token: &str, name: &str) -> Result<Option<Found>, Error>;

    fn upload(&self, client: &Client, token: &str, name: &str, body: &str) -> Result<(), Error>;

    /// `Ok(false)` when the file is not what the mode expects.
    fn replace(
        &self,
        client: &Client,
        token: &str,
        name: &str,
        body: &str,
        mode: Mode,
    ) -> Result<bool, Error>;

    fn rename(&self, client: &Client, token: &str, from: &str, to: &str) -> Result<(), Error>;

    /// The names of a folder, and the version of each file.
    fn versions(
        &self,
        client: &Client,
        token: &str,
        folder: &str,
    ) -> Result<Vec<(String, Option<String>)>, Error>;

    fn delete(&self, client: &Client, token: &str, name: &str) -> Result<(), Error>;

    /// Rename the folder of an earlier version, for the services that existed then.
    fn adopt(&self, _client: &Client, _token: &str, _from: &str, _to: &str) -> Result<(), Error> {
        Ok(())
    }
}

/// The methods every service writes the same way, on the functions of its module.
macro_rules! common {
    ($module:ident) => {
        fn provider(&self) -> &Provider {
            &self.provider
        }

        fn download(
            &self,
            client: &Client,
            token: &str,
            name: &str,
        ) -> Result<Option<Found>, Error> {
            $module::download(self, client, token, name)
        }

        fn upload(
            &self,
            client: &Client,
            token: &str,
            name: &str,
            body: &str,
        ) -> Result<(), Error> {
            $module::upload(self, client, token, name, body)
        }

        fn replace(
            &self,
            client: &Client,
            token: &str,
            name: &str,
            body: &str,
            mode: Mode,
        ) -> Result<bool, Error> {
            $module::replace(self, client, token, name, body, mode)
        }

        fn rename(&self, client: &Client, token: &str, from: &str, to: &str) -> Result<(), Error> {
            $module::rename(self, client, token, from, to)
        }

        fn versions(
            &self,
            client: &Client,
            token: &str,
            folder: &str,
        ) -> Result<Vec<(String, Option<String>)>, Error> {
            $module::versions(self, client, token, folder)
        }

        fn delete(&self, client: &Client, token: &str, name: &str) -> Result<(), Error> {
            $module::delete(self, client, token, name)
        }
    };
}

impl Drive for dropbox::Api {
    common!(dropbox);

    fn adopt(&self, client: &Client, token: &str, from: &str, to: &str) -> Result<(), Error> {
        dropbox::adopt(self, client, token, from, to)
    }
}

impl Drive for onedrive::Api {
    common!(onedrive);
}

impl Drive for google::Api {
    common!(google);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Service {
    Dropbox,
    OneDrive,
    Google,
}

impl Service {
    /// As written in the log and in the names of the reference copies.
    pub fn name(self) -> &'static str {
        match self {
            Self::Dropbox => "dropbox",
            Self::OneDrive => "onedrive",
            Self::Google => "google",
        }
    }

    pub fn drive(self) -> Box<dyn Drive> {
        match self {
            Self::Dropbox => Box::new(dropbox::Api::default()),
            Self::OneDrive => Box::new(onedrive::Api::default()),
            Self::Google => Box::new(google::Api::default()),
        }
    }
}
