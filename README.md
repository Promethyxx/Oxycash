<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/oxycash_dark.png">
    <img src="assets/oxycash_light.png" alt="Oxycash" width="320">
  </picture>
</p>

<h3 align="center">Rust portable GUI budget app</h3>

<p align="center">
  <a href="https://github.com/Promethyxx/Oxycash/releases"><img src="https://img.shields.io/github/v/release/Promethyxx/Oxycash" alt="Release"></a>
  <a href="https://github.com/Promethyxx/Oxycash/releases"><img src="https://img.shields.io/github/downloads/Promethyxx/Oxycash/total" alt="Downloads"></a>
  <a href="LICENSE.MD"><img src="https://img.shields.io/badge/license-GPL--3.0-blue.svg" alt="License"></a>
  <a href="https://www.rust-lang.org/"><img src="https://img.shields.io/badge/rust-2024%20edition-orange.svg" alt="Rust"></a>
</p>

- **Platforms:** `Android` · `Linux x64` · `Windows x64`
- **Languages:** English · French · Amharic · Bengali · Chinese (Simplified) · Dutch · German · Hausa · Hindi · Indonesian · Italian · Japanese · Korean · Marathi · Nigerian Pidgin · Polish · Portuguese (Brazil) · Russian · Spanish · Swahili · Tagalog · Tamil · Telugu · Thai · Turkish · Ukrainian · Vietnamese

Build: [BUILD.md](BUILD.md) · Privacy: [PRIVACY.md](PRIVACY.md)

## Screenshots

<p align="center">
  <img src="assets/screenshots/oxycash_dark_1.png" alt="Monthly budget, dark theme" width="49%">
</p>
<p align="center">
  <img src="assets/screenshots/oxycash_light_1.png" alt="Configuration, light theme" width="49%">
</p>

## Features

- Monthly budget: income, withdrawals, paid, to pay, forecast and balance, split between bank and cash
- Debts, savings and expenses (fixed, variable, withdrawals)
- Projection and charts
- Multiple profiles and 10 currencies
- 27 languages
- Tabs you can show or hide
- Light and dark themes, adjustable font size
- Local JSON storage, with optional synchronization through Nextcloud, Dropbox or WebDAV (kDrive...)
- Import and export of JSON profiles, CSV and OFX data

## Quick Start

1. Download the latest release from [Releases](https://github.com/Promethyxx/Oxycash/releases)
2. Run the executable - no installation needed
3. Set up your profile, it will be stored in a JSON
4. You can import or export JSON profile or CSV and OFX data
5. You can use it locally or through Webdav
6. Enjoy !

---
# Roadmap

## 🟢 IN PROGRESS
### fix:
- Fix the projection calculation
### chore:
- Add languages: Arabic, Egyptian Arabic, Iranian Persian, Urdu
## 🟡 NEXT
- WinGet release
### feat:
- Native cloud storage integrations: OneDrive, Google Drive, iCloud, MEGA, pCloud, Proton Drive
- Refunds and rebates as a percentage
- Oxyshop ↔ Oxycash link
- Automatic deduction of prices announced by Oxyshop
- Shares tracking
- Multi-user support
- Import from CSV and XLSX
- Encrypted environment
### fix:
- Fix the projection calculation
## 🔵 LATER
### ci:
- Automate WinGet updates through CI
---
