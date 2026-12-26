# Privacy Policy – Oxycash

Last updated: 2026-12-22

The developer of Oxycash (Promethyxx) does not collect, receive, sell or share any personal data. Oxycash has no account, no analytics, no telemetry, no advertising and no server operated by the developer.

Oxycash is a monthly budget app.

## Data stored on your device

Your budget entries, settings, local backups, a sync log and your WebDAV or Nextcloud address and credentials are stored on your device. If you set the optional password of a profile, the budget entries and local backups of that profile are encrypted (XChaCha20-Poly1305, with a key protected by your password); a forgotten password cannot be recovered. Settings, the log and files you export are not encrypted. Synchronized copies are only encrypted if you set a cloud passphrase for the profile (XChaCha20-Poly1305, with a key derived from the passphrase by Argon2id); the passphrase is kept like the sign-in tokens below, and a forgotten one cannot be recovered. It covers the budget files and server backups written from then on: the list of profile names, older backups and the single file left by early versions stay unencrypted. WebDAV passwords and the Dropbox, OneDrive and Google Drive sign-in tokens are stored in your system's secure vault (Windows Credential Manager, the Secret Service on Linux, such as KWallet or GNOME Keyring, or the Android Keystore). If no vault is available, they are stored unencrypted in the app's local configuration file.

On Android, the optional home screen widget shows the bank, cash and total balances of the current month to anyone who can see your home screen, even when the profile has a password. Remove the widget to hide them.

## Network connections

Oxycash connects to the network if you set up synchronization or add an entry to the Rates tab.

The Rates tab downloads exchange rates from [Frankfurter](https://frankfurter.dev) (`api.frankfurter.dev`). The request holds your currency code and the code of each currency or metal in the tab, never the quantities. As with any web request, the service sees your IP address.

With synchronization, your data and backups are then sent to the service **you** choose: a WebDAV or Nextcloud server, your Dropbox, your OneDrive, or your Google Drive. The Dropbox sign-in grants Oxycash read and write access to your whole Dropbox so that shared folders can be used; Oxycash only reads and writes its own files in the folder you choose. The OneDrive sign-in grants Oxycash access to its own app folder in your OneDrive only (`Apps`), not to your other files. The Google Drive sign-in uses the `drive.appdata` permission: Oxycash can only read and write its own hidden application data folder, and cannot see any other file in your Drive. The developer has no access to that server. Its own privacy policy applies. Only `https://` addresses are accepted, so the connection is encrypted.

## Google user data

Oxycash's use of information received from Google APIs adheres to the [Google API Services User Data Policy](https://developers.google.com/terms/api-services-user-data-policy), including the Limited Use requirements. The data Oxycash stores in your Google Drive is only your own Oxycash data files. It is used only to synchronise the app between your devices. It is not transferred to anyone, not used for advertising, and not read by any person. Sign-in happens in your web browser: Oxycash never sees your Google password, only an access token that you can revoke at any time in your Google Account under Security > Third-party access.

## Deleting your data

Use **Clear** in the Cloud settings to remove a saved password or token, then remove the app's data folder. On Android, uninstall the app and leave the option to keep its data unticked. On Windows and Linux, Oxycash keeps its data in the `oxycash` folder of your documents, which stays after uninstalling: delete that folder yourself. If your documents are synchronized (OneDrive for example), a copy goes there. Files synced to a service must be deleted on that service; for Google Drive, remove the app's data through your Google Account under Security > Third-party access.

## Contact

Questions: https://github.com/Promethyxx/Oxycash/issues
