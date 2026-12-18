# Privacy Policy – Oxycash

Last updated: 2026-12-17

The developer of Oxycash (Promethyxx) does not collect, receive, sell or share any personal data. Oxycash has no account, no analytics, no telemetry, no advertising and no server operated by the developer.

Oxycash is a monthly budget app.

## Data stored on your device

Your budget entries, settings, local backups, a sync log and your WebDAV or Nextcloud address and credentials are stored on your device. If you set the optional master password, your budget entries and local backups are encrypted (XChaCha20-Poly1305, with a key protected by your password); a forgotten password cannot be recovered. Settings, the log, files you export and synchronized copies are not encrypted. WebDAV passwords and the Dropbox and OneDrive sign-in tokens are stored in your system's secure vault (Windows Credential Manager, the Secret Service on Linux, such as KWallet or GNOME Keyring, or the Android Keystore). If no vault is available, they are stored unencrypted in the app's local configuration file.

## Network connections

Oxycash only connects to the network if you set up synchronization. Your data and backups are then sent to the service **you** choose: a WebDAV or Nextcloud server, your Dropbox, or your OneDrive. The Dropbox sign-in grants Oxycash read and write access to your whole Dropbox so that shared folders can be used; Oxycash only reads and writes its own files in the folder you choose. The OneDrive sign-in grants Oxycash access to its own app folder in your OneDrive only (`Apps`), not to your other files. The developer has no access to that server. Its own privacy policy applies. Use an `https://` address so the connection is encrypted.

## Deleting your data

Use **Clear** in the Cloud settings to remove a saved password or token, then remove the app's data folder. On Android, uninstall the app and leave the option to keep its data unticked. On Windows and Linux, Oxycash keeps its data in the `oxycash` folder of your documents, which stays after uninstalling: delete that folder yourself. If your documents are synchronized (OneDrive for example), a copy goes there. Files synced to a service must be deleted on that service.

## Contact

Questions: https://github.com/Promethyxx/Oxycash/issues
