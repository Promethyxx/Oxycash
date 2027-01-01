## [4.0.4] - 2027-01-01

### 🐛 Bug Fixes

- *(ui)* Name lines, debts and savings by id instead of their place
- *(deps)* Update zbus and zvariant for RUSTSEC-2026-0740, 0741 and 0752

### 🚜 Refactor

- *(callbacks)* Share the window and state prologue between callbacks
- *(ui)* Type the edited fields with enums instead of strings
- *(cloud)* Put Dropbox, OneDrive and Google Drive behind one trait
- *(settings)* Keep one main account instead of three token fields
- Make the layers depend one way

## [4.0.3] - 2026-12-31

### 📚 Documentation

- *(readme)* Update screenshots

### 🚜 Refactor

- Group the source files by domain
- *(i18n)* Generate the Slint strings from the English file
- Split the largest modules into smaller files

### ⚙️ Miscellaneous Tasks

- *(screenshots)* Capture three tabs per language
## [4.0.2] - 2026-12-31

### 🚀 Features

- *(i18n)* Add Slovenian
- *(ui)* Rename the Config tab to Settings

### 📚 Documentation

- Add Scoop installation instructions

### 🚜 Refactor

- Group the callbacks in their own module
- Split the config module into settings

### ⚙️ Miscellaneous Tasks

- *(deny)* Ignore RUSTSEC-2026-0724 until zbus 6.9 is usable
- Update the Scoop manifest on release
## [4.0.1] - 2026-12-26

### 🚀 Features

- *(storage)* Refuse data written by a newer format
- *(sync)* Encrypt cloud files with an optional passphrase
- *(storage)* Restore a damaged profile from its latest backup
- *(sync)* Show when the last synchronisation succeeded
- Undo the last changes
- Search lines across all months and years
- Allow years up to 2040
- *(month)* Remove the carried balance card

### 🐛 Bug Fixes

- *(storage)* Never overwrite or sync an unreadable profile
- *(security)* Never encrypt with a key that could not be saved
- *(storage)* Report changes that cannot be written
- *(security)* Reschedule reminders when the password changes
- *(import)* Keep identical payments of two accounts apart
- *(storage)* Never take a deleted file for a removal
- *(i18n)* Say that cloud files are encrypted only with cloud encryption
- *(webdav)* Send the real version in the user agent
- *(security)* Try the system vault again after a failure
- *(sync)* Reject Nextcloud credentials naming another server
- *(import)* Refuse oversized files
- *(security)* Create exported files readable by their owner only
- *(month)* Show the To pay card before the Paid card
- *(month)* Make the card totals larger than their parts
- Always show amounts with two decimals
- *(month)* Keep the cards at the height of their content
- *(month)* Use the section colours in the payments chart
- *(month)* Recolour the withdrawals, To pay and Paid totals
- *(month)* Show the withdrawals total in yellow
- *(month)* Show the Paid total in mauve

### 📚 Documentation

- Update roadmap, mention the Microsoft Store and cryptocurrencies
- Describe search, undo, cloud encryption and backup restore

### ⚡ Performance

- Back up to the server on close instead of after every sync
- Group changes typed in a row into one sync

### 🚜 Refactor

- [**breaking**] Keep each year in a single file
- [**breaking**] Group the shared lists in one file and move the sync files out of the profiles

### ⚙️ Miscellaneous Tasks

- Merge coverage and Scorecard workflows
- Run fuzz, coverage and Scorecard weekly
- Keep the release write token away from builds
- Sign the APK from the environment instead of Cargo.toml
## [3.9.2] - 2026-12-23

### 🐛 Bug Fixes

- *(android)* Keep the app data out of the system backup
- Open the year of the current budget month at launch
## [3.9.1] - 2026-12-22

### 🚀 Features

- *(security)* Give each profile its own password

### 🐛 Bug Fixes

- *(tabs)* Let the fiscal year tab be hidden
- *(sync)* Keep the reference copy across token renewals
- *(cloud)* Require https and trusted hosts
- *(security)* Lock and decrypt safely
- *(android)* Export debts and savings to Download
- *(import)* Reject invalid hidden column counts
- *(profiles)* Never create an empty slug
- *(import)* Keep identical camt operations
- *(security)* Restrict log file permissions

### 📚 Documentation

- *(privacy)* Describe the widget

### ⚡ Performance

- *(sync)* Read only the files that changed
- *(sync)* Back up to the cloud at most once an hour

### 🧪 Testing

- *(import)* Move the hidden column test into the test module
- *(fuzz)* Cover importers and merge

### ⚙️ Miscellaneous Tasks

- Pin cargo-apk2

### ◀️ Revert

- Back up to the cloud at most once an hour
## [3.9.0] - 2026-12-22

### 🚀 Features

- *(rates)* Add a tab for currencies and precious metals from Frankfurter
- *(books)* Let the fiscal year start in any month
- *(books)* Add an opening balance, carry it over and show a statement of assets
- *(books)* Keep a trace of the lines deleted in accounting mode
- *(books)* Close a fiscal year and export a PDF report for the general assembly
- *(import)* Read camt.053 and camt.054 statements
- *(members)* Add members and clients and invoice their yearly fees
- *(invoices)* Create Swiss QR-bills for open invoices

### 🐛 Bug Fixes

- *(export)* Save the JSON export as a single .json file
- *(export)* Add payment dates to the CSV export
- *(rates)* Download the rates of entries added during a refresh
- *(rates)* Save and synchronize the holdings with the profile
- *(ui)* Pass amounts as formatted text to keep every cent
- Repair what the full checks found
- *(fuzz)* Follow the model into its folder
- Build the screenshots feature again
- *(books)* Show the accounting cards and a carried balance that adds up
- *(android)* Build the library again

### 📚 Documentation

- Update roadmap
- Describe the fiscal year screen and the camt import
- Add roadmap link to README

### 🚜 Refactor

- *(android)* Replace Java with Kotlin for the reminder job
- *(ui)* Group exports above imports in the settings
- *(model)* Replace section name strings with an enum
- Replace string errors with a crate error type
- Move the application into the library and keep main thin
- *(model)* Split the model into submodules
- *(storage)* Split the storage into submodules
- *(settings)* Split the settings callbacks by topic
- *(ui)* Split the settings view

### ⚙️ Miscellaneous Tasks

- *(release)* 3.9.0
## [3.8.0] - 2026-12-21

### 🚀 Features

- Add name field under each month list and frame sections
- Add monthly sheets to the report and a CSV export
- Date each line and debt when it changes
- Keep both values when two devices change the same one
- Add a screen to settle sync conflicts
- Read OFX, CSV and XLSX bank statements
- Add a preview screen to import bank statements on desktop
- Export one editable sheet for each part of the app
- Read the exported workbook back
- Reimport an edited Excel export on desktop

### 🐛 Bug Fixes

- Stop ignoring the fuzz targets folder
- Save Android exports to Download/Oxycash
- *(security)* Restrict local file permissions

### 📚 Documentation

- Update README badges and fix image paths
- Update changelog
- Require tests for new functionality
- Add usage documentation and OpenSSF badge
- Add OpenSSF Scorecard badge

### 🧪 Testing

- Add fuzz targets for data and input parsing
- Add interface tests for the main flows
- Give each test its own data folder
- Cover synchronisation against a local WebDAV server
- Cover budget, debt, savings and settings actions
- Cover import, restore and conflict settling

### ⚙️ Miscellaneous Tasks

- Fix wrong location
- Run fuzzing only on demand
- Add manual OpenSSF Scorecard workflow
- Pin actions by SHA and limit write permissions
- Update deps
- Sort cargo toml
- Add test coverage and badge
- Show per-file coverage in the coverage run
- Lock Cargo dependency resolution
## [3.7.0] - 2026-12-20

### 🚀 Features

- *(dev)* Add screenshots feature to capture every language
- *(dev)* Use demo data in an isolated folder for screenshots

### 📚 Documentation

- *(readme)* Rename screenshots
- Remove the accounting mode and association items from the roadmap

### 💼 Other

- Update Cargo.lock
## [3.6.0] - 2026-12-20

### 🚀 Features

- *(categories)* Rename categories and track them by stable id
- *(month)* Pick the category from the line on desktop
- *(categories)* Add locked Debt and Credit card categories and starting categories
- *(debts)* Link month lines to debts through the category
- *(debts)* Add an optional yearly rate and monthly fee to any debt
- *(month)* Show a clickable category on every line, on Android too
- *(profiles)* Choose a budget or accounting mode for each profile
- *(profiles)* Hide the budget-only tabs in accounting mode
- *(invoices)* Add an invoices tab to the accounting mode
- *(invoices)* Show the overdue total next to the amount owed
- *(report)* Export the year as an Excel report
- *(categories)* Set a yearly budget per category and compare it with the spending
- *(vat)* Add VAT rates, a default rate per category and a VAT sheet in the report
- *(journal)* Add a searchable journal of every entry in accounting mode
- *(vat)* Let a line override the rate of its category
- *(reminders)* Remind about unpaid invoices that are due or overdue

### 🐛 Bug Fixes

- *(charts)* Show percentages with two decimals that add up to 100
- *(ui)* Select winit backend and set xdg app id on desktop

### 📚 Documentation

- Update roadmap
- Update roadmap
- Update ROADMAP
- Update ROADMAP
- Plan the budget and accounting modes in the roadmap
- Move invoices out of the roadmap, keep the reminders
- Excel report export is done, PDF remains
- Budget per category is done, the fiscal year remains
- VAT by category is done, the per-line rate remains
- Move the accounting mode work to in progress

### ⚙️ Miscellaneous Tasks

- Bump version to 3.6.0
## [3.5.0] - 2026-12-19

### 🚀 Features

- *(tabs)* Keep the visible tabs per profile
- *(tutorial)* Add a per-profile tutorial with a setting to show it again
- *(oauth)* Keep the refresh token a service issues
- *(onedrive)* Sync through the app folder of a OneDrive
- *(settings)* Add OneDrive to the cloud services
- *(oauth)* Send an optional client secret with the token request
- *(google)* Sync profiles to the app data folder of Google Drive
- *(settings)* Add Google Drive sign-in to the cloud picker

### 📚 Documentation

- Mention OneDrive sync
- Mention Google Drive sync
- Update changelog

### ⚙️ Miscellaneous Tasks

- Bump version to 3.2.0
- Bump version to 3.3.0
- Bump version to 3.4.0.
- Bump version to 3.5.0
## [3.1.1] - 2026-12-17

### 🚜 Refactor

- *(ui)* Remove the duplicate category manager from settings

### ⚙️ Miscellaneous Tasks

- Bump version to 3.1.1

### 💼 Other

- Raise the minimum Rust version to 1.100
## [3.1.0] - 2026-12-17

### 🚀 Features

- *(ui)* Show the category on Android lines and align it in a column on desktop
- [**breaking**] Rename the oxycash_config folders to oxycash and migrate them on first use
- *(config)* Keep data in the documents folder on Windows and Linux
- *(backup)* Keep the 30 newest backups of each profile and year

### 🐛 Bug Fixes

- *(sync)* Read files in parallel, drop the periodic check and keep the window responsive on close
- *(export)* Lay the exported years out as on the server
- *(cloud)* Do not repeat a folder the server address already holds and show the real path
- *(config)* Restore the Android build after the settings rename

### 🚜 Refactor

- Rename the app settings and keep sync copies inside each profile

### ⚙️ Miscellaneous Tasks

- Bump version to 2.1.2
- Bump version to 2.2.0
- Bump version to 2.2.1
- Bump version to 3.0.0
- Remove the stale config.rs left at the repository root
- Bump version to 3.1.0
## [2.1.1] - 2026-12-17

### 🚀 Features

- *(storage)* [**breaking**] Keep each profile as a folder with one file per month
- *(storage)* Keep rebates and projection per year and import a folder

### 🐛 Bug Fixes

- *(nav)* Apply the picked month or year before closing the list
- *(security)* Require https for sync and harden password, server input and log handling
- *(data)* Reset every year behind a confirmation and import a profile folder as a new profile

### 📚 Documentation

- Extract roadmap from README and add ROADMAO.MD
- Update ROADMAP

### ⚙️ Miscellaneous Tasks

- Bump version to 1.13.2
- Bump version to 1.14.0
- Bump version to 2.0.0
- Bump version to 2.1.0
- Bump version to 2.1.1
## [1.13.1] - 2026-12-16

### 🚀 Features

- *(nav)* Pick the year next to the month, no longer in settings
- *(charts)* Add the income share pie

### 🐛 Bug Fixes

- *(nav)* Stop the tab bar scrolling past the last tab

### ⚙️ Miscellaneous Tasks

- Bump version to 1.13.0
- Bump version to 1.13.1
## [1.12.0] - 2026-12-16

### 🚀 Features

- *(month)* Show the category next to the line name on desktop
- *(settings)* Type the month start day, up to 31

### 🐛 Bug Fixes

- *(month)* Draw the recurrence icon missing from the fonts
- *(month)* Translate the recurrence popup title

### ⚙️ Miscellaneous Tasks

- Bump version to 1.11.0
- Bump version to 1.11.1
- Bump version to 1.12.0
## [1.10.0] - 2026-12-16

### 🚀 Features

- *(ui)* Replace month tabs with a month button and dropdown
- *(debts)* Add receivable debts booked as income
- *(debts)* Move optional fields into a notes card with custom fields
- *(categories)* Add a categories tab and a category pie chart
- *(settings)* Choose the day the budget month starts

### 🐛 Bug Fixes

- Reject non finite amounts and stop overwriting concurrent sync writes
- *(android)* Import the month detection on every platform
- Keep user data when the app is removed
- *(windows)* Keep Store data in the documents folder

### 🚜 Refactor

- *(money)* Count amounts in cents

### 🎨 Styling

- Apply rustfmt to the category charts

### ⚙️ Miscellaneous Tasks

- Bump version to 1.8.0
- Bump version to 1.9.0
- Bump version to 1.10.0
## [1.7.1] - 2026-12-15

### 🐛 Bug Fixes

- *(crypt)* Sync file and directory before and after atomic replace
- *(storage)* Keep local edits of a profile renamed on another device

### 📚 Documentation

- Add macOS ARM64 to supported platforms
- Fix README typos and heading levels

### 🚜 Refactor

- *(push)* Split push.rs into one module per view

### 🧪 Testing

- Cover merge, summary, debts and years edge cases

### ⚙️ Miscellaneous Tasks

- Set rust-version to 1.96
- Add issue templates
- Bump version to 1.7.1
## [1.7.0] - 2026-12-14

### 🚀 Features

- Reorganize the settings, add automatic language and schedule the payment reminder
- Add per-year budgets and let the export pick a profile and a year
- List years from 2000 to 2030 and export or import a profile or a single year

### ⚙️ Miscellaneous Tasks

- Bump version to 1.7.0
## [1.6.1] - 2026-12-14

### 🚀 Features

- Add 13 languages with embedded Noto fonts and rename Viability to Projection
- Add 12 more languages
- Sort languages by English name
- Add Dropbox and Nextcloud browser sign-in
- Add cloud folder setting
- Add cloud folder setting
- Add payment details, reminders, charts and optional master password
- Set the starting amount and increase of each projection column
- Merge changes from several people on a shared budget
- Add a tab for discounts and refunds
- Encrypt local data with the master password
- Add macOS support

### 🐛 Bug Fixes

- Wrong location
- *(android)* Remove needless returns in path
- Accept typed reminder dates and log unreadable ones
- Explain sync and sign-in port error

### 📚 Documentation

- Update the list of languages
- Update README and changelog
- Add local data encryption to the roadmap (README.md)

### ⚡ Performance

- Cache the merged translations

### ⚙️ Miscellaneous Tasks

- *(release)* 1.3.0
- (release) 1.4.0
- (release) 1.5.0
- Run the checks before a release and build the Flatpak on demand
- Remove the README copied into i18n
- Add on-demand macOS DMG workflow
## [1.2.0] - 2026-12-12

### 📚 Documentation

- Update README

### ⚙️ Miscellaneous Tasks

- Publish updates to the Microsoft Store
## [1.1.0] - 2026-12-11

### 🐛 Bug Fixes

- *(android)* Silence unused variable warnings in desktop-only code
- *(android)* Use budget month for widget balance
- *(android)* Remove widget diagnostic toast

### 📚 Documentation

- Update README
- Update BUILD.md and align README with other projects
- Update README
- Update README
- Add screenshots, features and badges to README
- Move license to links line
- Update README
- Update README

### ⚙️ Miscellaneous Tasks

- Attach MSIX package to the release
- Fix wrong location
- Install cargo-apk2 from fork with receiver support
- Install cargo-apk2 from crates.io

### 💼 Other

- Add oxycash cargo profile for local release signing
- Add oxycash cargo profile for local release signing
- Android sdk version 28 >31
- Prepare for 1.1.0 docs: update changelog
## [1.0.0] - 2026-12-07

### 🐛 Bug Fixes

- Sync WebDAV in the background

### 📚 Documentation

- Update changelog

### 🎨 Styling

- Match Oxycash header title

### ⚙️ Miscellaneous Tasks

- Build MSIX package for the Microsoft Store
- Bump version to 1.0.0
## [0.10.5] - 2026-12-07

### 📚 Documentation

- Update README roadmap
- Update changelog

### ⚙️ Miscellaneous Tasks

- Set ANDROID_NDK_ROOT to installed NDK
- Add deny.toml
- Replace logo with transparent round version
- Update assets
- Update
- Update flatpak
- Add license to cargo
- Update deps
- Update deps
- Cargo apk to cargo-apk2

### 💼 Other

- Update deps and code for jiff 1
## [0.9.5] - 2026-11-25

### 🚀 Features

- Add option to disable tabs
- Show app version in header

### 📚 Documentation

- Update README roadmap
- Rename CONTRIBUTING.md
- Update README roadmap
- Update README roaadmap
- Add SECURITY.md
- Update README roadmap

### ⚙️ Miscellaneous Tasks

- Update dependencies
- Add git-cliff config
- Move dirs to Android-only dependencies
- Replace chrono with jiff
- Bump action-gh-release to v3
- Use NDK 30 for Android build
## [Latest] - 2026-03-19
