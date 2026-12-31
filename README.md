<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/oxycash_dark.png">
    <img src="assets/oxycash_light.png" alt="Oxycash" width="320">
  </picture>
</p>

<h3 align="center">Rust portable GUI budget app</h3>

<p align="center">
  <a href="https://github.com/Promethyxx/Oxycash/actions/workflows/oxycash_ci.yml"><img src="https://github.com/Promethyxx/Oxycash/actions/workflows/oxycash_ci.yml/badge.svg" alt="CI"></a>
  <a href="https://github.com/Promethyxx/Oxycash/actions/workflows/oxycash_fuzz.yml"><img src="https://github.com/Promethyxx/Oxycash/actions/workflows/oxycash_fuzz.yml/badge.svg" alt="Fuzz"></a>
  <a href="https://github.com/Promethyxx/Oxycash/actions/workflows/oxycash_coverage_and_scorecard.yml"><img src="https://img.shields.io/endpoint?url=https%3A%2F%2Fraw.githubusercontent.com%2FPromethyxx%2FOxycash%2Fbadges%2Fcoverage.json" alt="Coverage"></a>
  <a href="https://www.bestpractices.dev/projects/18467"><img src="https://www.bestpractices.dev/projects/18467/badge" alt="OpenSSF Best Practices"></a>
  <a href="https://scorecard.dev/viewer/?uri=github.com/Promethyxx/Oxycash"><img src="https://api.scorecard.dev/projects/github.com/Promethyxx/Oxycash/badge" alt="OpenSSF Scorecard"></a>
</p>

<p align="center">
  <a href="https://github.com/Promethyxx/Oxycash/releases"><img src="https://img.shields.io/github/v/release/Promethyxx/Oxycash" alt="Release"></a>
  <a href="https://github.com/Promethyxx/Oxycash/releases"><img src="https://img.shields.io/badge/platforms-Android%20%7C%20Linux%20%7C%20macOS%20%7C%20Windows-lightgrey" alt="Platforms"></a>
  <a href="Cargo.toml"><img src="https://img.shields.io/badge/dynamic/toml?url=https%3A%2F%2Fraw.githubusercontent.com%2FPromethyxx%2FOxycash%2FHEAD%2FCargo.toml&query=%24.package%5B%27rust-version%27%5D&suffix=%2B&label=rust&color=orange" alt="Rust"></a>
  <a href="LICENSE.MD"><img src="https://img.shields.io/badge/license-GPL--3.0-blue.svg" alt="License"></a>
</p>

<p align="center">
  <a href="https://github.com/Promethyxx/Oxycash/issues"><img src="https://img.shields.io/badge/testers-wanted-brightgreen" alt="Testers wanted"></a>
</p>

<details>
<summary><b>Languages</b> (28)</summary>
<br>
<table align="center">
  <tr>
    <td align="center">English</td>
    <td align="center">Français</td>
    <td align="center">Deutsch</td>
    <td align="center">Español</td>
    <td align="center">Italiano</td>
  </tr>
  <tr>
    <td align="center">Nederlands</td>
    <td align="center">Polski</td>
    <td align="center">Português (Brasil)</td>
    <td align="center">Türkçe</td>
    <td align="center">Русский</td>
  </tr>
  <tr>
    <td align="center">Українська</td>
    <td align="center">简体中文</td>
    <td align="center">日本語</td>
    <td align="center">한국어</td>
    <td align="center">ไทย</td>
  </tr>
  <tr>
    <td align="center">Tiếng Việt</td>
    <td align="center">Bahasa Indonesia</td>
    <td align="center">Tagalog</td>
    <td align="center">हिन्दी</td>
    <td align="center">বাংলা</td>
  </tr>
  <tr>
    <td align="center">मराठी</td>
    <td align="center">தமிழ்</td>
    <td align="center">తెలుగు</td>
    <td align="center">አማርኛ</td>
    <td align="center">Hausa</td>
  </tr>
  <tr>
    <td align="center">Kiswahili</td>
    <td align="center">Naijá</td>
    <td align="center">Slovenščina</td>
  </tr>
</table>
</details>

Roadmap: [ROADMAP.MD](ROADMAP.MD)

Usage: [USAGE.md](USAGE.md) · Build: [BUILD.md](BUILD.md) · Privacy: [PRIVACY.md](PRIVACY.md)

## Screenshots

<p align="center">
  <img src="assets/screenshots/Oxycash_en_1.png" alt="Monthly budget, dark theme" width="49%">
</p>
<p align="center">
  <img src="assets/screenshots/Oxycash_en_2.png" alt="Expenses, light theme" width="49%">
</p>
<p align="center">
  <img src="assets/screenshots/Oxycash_en_3.png" alt="Charts, dark theme" width="49%">
</p>

## Features

- Monthly budget: income, withdrawals, paid, to pay, forecast and balance, split between bank and cash
- Debts, savings and expenses (fixed, variable, withdrawals)
- Projection and charts
- Currencies, precious metals and cryptocurrencies held, at the daily rate, with their change over 1, 3, 6 and 12 months
- Multiple profiles and 10 currencies
- 28 languages
- Search by name or amount across all months and years
- Undo of the last changes
- Tabs you can show or hide
- Light and dark themes, adjustable font size
- Local JSON storage, with optional synchronization through Nextcloud, Dropbox, OneDrive, Google Drive or WebDAV (kDrive...)
- Optional passphrase encryption of the files sent to the cloud
- Daily local backup, restored in one click if a profile file becomes unreadable

## Quick Start

1. Download the latest release from [Releases](https://github.com/Promethyxx/Oxycash/releases)

   On Windows, Oxycash is also on the [Microsoft Store](https://apps.microsoft.com/detail/9P2L4CJ1GX05): `winget install 9P2L4CJ1GX05 --source msstore`

   On Windows, Oxycash can also be installed with [Scoop](https://scoop.sh):

   ```powershell
   scoop bucket add promethyxx https://github.com/Promethyxx/scoop-bucket
   scoop install promethyxx/oxycash
   ```
2. Run the executable - no installation needed
3. Set up your profile, it will be stored in a JSON
4. You can import or export JSON profiles
5. You can use it locally or through Webdav
6. Enjoy!

---
