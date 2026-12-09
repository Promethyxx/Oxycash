<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/oxycash_dark.png">
    <img src="assets/oxycash_light.png" alt="Oxycash" width="320">
  </picture>
</p>

<h3 align="center">Rust portable GUI budget app</h3>

<p align="center">
  <a href="../../releases"><img src="https://img.shields.io/github/v/release/Promethyxx/Oxycash" alt="Release"></a>
  <a href="../../releases"><img src="https://img.shields.io/github/downloads/Promethyxx/Oxycash/total" alt="Downloads"></a>
  <a href="LICENSE.MD"><img src="https://img.shields.io/badge/license-GPL--3.0-blue.svg" alt="License"></a>
  <a href="https://www.rust-lang.org/"><img src="https://img.shields.io/badge/rust-2024%20edition-orange.svg" alt="Rust"></a>
</p>

- **Platforms:** `Android` · `Linux x64` · `Windows x64`
- **Languages:** English · French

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
- Viability and charts
- Multiple profiles and 10 currencies
- Tabs you can show or hide
- Light and dark themes, adjustable font size
- Local JSON storage, with optional WebDAV synchronization (Nextcloud, kDrive...)
- Import and export of JSON profiles, CSV and OFX data

## Quick Start

1. Download the latest release from [Releases](../../releases)
2. Run the executable - no installation needed
3. Set up your profile, it will be stored in a JSON
4. You can import or export JSON profile or CSV and OFX data
5. You can use it locally or through Webdav
6. Enjoy !

## License

This project is licensed under the GNU General Public License v3.0 — see [LICENSE.MD](LICENSE.MD) for details.

---
# Roadmap

## 🟢 IN PROGRESS
- MS Store release
## 🟡 NEXT
- WinGet release
### feat:
- Native cloud storage integrations: OneDrive, Google Drive, Dropbox, iCloud, MEGA, pCloud, Proton Drive
- Refunds and rebates as a percentage
- Oxyshop ↔ Oxycash link
- Automatic deduction of prices announced by Oxyshop
- Shares tracking
- Multi-user support
- Import from CSV and XLSX
- Encrypted environment
### fix:
- Fix the viability calculation
### refactor:
- Rename "Viability" to "Projection"
### chore:
- Add languages: Portuguese, Spanish, German, Dutch, Italian, Arabic, Turkish, Mandarin, Korean, Russian, Japanese, Hindi, Polish, Ukrainian
## 🔵 LATER
### ci:
- Automate WinGet updates through CI
---
