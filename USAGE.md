# Usage

Oxycash is a graphical application. Its external interface is made of its screens, the files it reads and writes, and the optional cloud synchronization.

## Screens

| Screen | Input | Output |
|---|---|---|
| Months (January to December) | Income, withdrawals, fixed and variable costs, payments, due dates, document numbers, categories | Income, paid, to pay, forecast and balance, split between bank and cash |
| Debts | Debts owed or owed to you, rate, fee, notes | Paid and remaining amounts, totals |
| Invoices (accounting mode) | Invoices and due dates | Partial, paid and overdue status |
| Journal (accounting mode) | Search | All recorded entries |
| Savings | Projects and entries | Totals |
| Expenses | None, filled from the months | Yearly table of expenses |
| Rates | Quantities of currencies and precious metals (troy ounces) | Value in your currency, total, change over 1, 3, 6 and 12 months |
| Projection | Salary brackets and monthly costs | Monthly simulation |
| Charts | None | Income, expenses and category charts |
| Rebates | Discounts and refunds | Adjusted bills |
| Categories | Names, yearly budgets, VAT rates | Spending compared with the budget |
| Fiscal year | First month of the year, opening balance; in accounting mode, members and clients, the account to be paid and open invoices | Statement of assets, closing of the year, PDF report, fee invoices and Swiss QR-bills |
| Config | Profiles, language, currency, theme, tabs, cloud, password, import and export | |

Each profile has its own data, in either budget or accounting mode.

## Exports

| Export | Format | Content |
|---|---|---|
| JSON (Config, Export) | `.json` | A profile, one year or all years, in one file |
| Excel (Config, Export) | `.xlsx` | The displayed year: editable sheets for each part of the app, summary sheets marked `Σ`, and a hidden sheet with a full copy of the data |
| CSV (Config, Export) | `.csv` | The lines of the displayed year |
| Export (Debts, Savings) | `.json` | The debts or the savings |
| PDF (Fiscal year) | `.pdf` | The annual accounts: opening balance, income and expenses by category, statement of assets and journal |
| QR-bill (Fiscal year) | `.pdf` | An invoice with its Swiss payment slip, in CHF or EUR |

The CSV file is UTF-8 with a BOM, separated by semicolons, with a dot as decimal separator. Its columns are, in order: month, section, name, category, bank, cash, paid, payment dates, due date, document number. The headers follow the language of the application.

On Android, the JSON, Excel, CSV and PDF files are saved in `Download/Oxycash`. This folder is public: other apps with access to files can read them, and they are not encrypted.

## Imports

Imports are available on desktop.

| Import | Accepted input | Effect |
|---|---|---|
| JSON (Config, Import) | `.json` | A whole profile creates a new profile, other data goes into the selected year |
| Import a folder | Exported profile or year folder | A profile folder creates a new profile, a year folder goes into the selected profile and year |
| Excel (Config, Import) | `.xlsx` written by Oxycash | Shows the changes, then replaces the data of the displayed year once confirmed |
| Import a bank statement | `.xml` (camt.053, camt.054), `.csv`, `.ofx`, `.qfx`, `.xlsx`, `.xlsm` | Files each operation in its month, ignoring those already imported |
| Import (Debts, Savings) | `.json` | The debts or the savings |

For a bank statement in table form, the date, label and amount (or debit and credit) columns can be chosen. An expense pays a planned line with the same amount and a similar name, otherwise it is added to the variable costs.

For the Excel reimport, keep the sheets and their columns. The `Σ` sheets are computed and are not read back.

## Search and undo

🔍 finds the lines of the months whose name contains the text, or whose amount is exactly the number typed, in every year. Choosing a result opens its month.

↶ takes back the last change, up to 20. Changes received from other devices are kept. The history is cleared when the application is closed and when another year or profile is opened.

## Fiscal year

The months stay filed by calendar year; the fiscal year, which may start in any month, sets the period of the opening balance, the closing and the report. In the fiscal year figures and report, the balance of each month is carried over to the next ones.

A closed year refuses changes to its months until it is reopened. Debts and invoices are not locked. In accounting mode a deleted line stays in the journal, marked as cancelled.

A QR-bill is made for the client of the same name in the list of members and clients. It needs a Swiss or Liechtenstein IBAN and the address of both parties.

## Data storage and synchronization

Data is stored locally as JSON files. On Windows and Linux the default folder is `oxycash` in your Documents, and it can be changed in Config.

Synchronization is optional: Nextcloud, WebDAV (including a second server), Dropbox, OneDrive and Google Drive. Plain HTTP is refused, except on the local machine. Config shows when the last synchronization succeeded.

### Cloud encryption

The files sent to the cloud can be encrypted with a passphrase of at least 8 characters, set for each profile in Config. Type the same passphrase on every device and share it with the members of the budget. If it is forgotten, the cloud copy cannot be read. Update every device before turning it on, and turn it off on every device to stop it. The list of profile names and the files already saved in the cloud as backups or by earlier versions are not encrypted.

### Backups

With local backup turned on in Config, a copy of the profile is made each day it is opened. If one of its files becomes unreadable, nothing is saved or synchronized, and the lock screen offers to restore the latest readable backup.

## Rates

Rates are daily reference rates from [Frankfurter](https://frankfurter.dev), downloaded when the tab is opened and kept for offline use. The currency of the settings must be a currency code or one of `$`, `€`, `£`, `¥`. The holdings are saved and synchronized with the profile; they are not part of the Excel and CSV files.

## Security

Each profile can have its own optional password. It is asked each time the profile is opened, and it encrypts the local data files of that profile. A forgotten password makes them unreadable, the other profiles stay usable. From the lock screen you can switch to another profile. A protected profile has to be open to be exported, imported into or deleted. A password set for the whole application by an earlier version now protects every profile. Exports and the log are not encrypted, and cloud files only with [cloud encryption](#cloud-encryption).

To report a vulnerability, see [SECURITY.md](SECURITY.md). For privacy, see [PRIVACY.md](PRIVACY.md).
