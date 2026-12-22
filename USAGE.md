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
| Config | Profiles, language, currency, theme, tabs, cloud, password, import and export | |

Each profile has its own data, in either budget or accounting mode.

## Exports

| Export | Format | Content |
|---|---|---|
| JSON (Config, Export) | `.json` | A profile, one year or all years, in one file |
| Excel (Config, Export) | `.xlsx` | The displayed year: editable sheets for each part of the app, summary sheets marked `Σ`, and a hidden sheet with a full copy of the data |
| CSV (Config, Export) | `.csv` | The lines of the displayed year |
| Export (Debts, Savings) | `.json` | The debts or the savings |

The CSV file is UTF-8 with a BOM, separated by semicolons, with a dot as decimal separator. Its columns are, in order: month, section, name, category, bank, cash, paid, payment dates, due date, document number. The headers follow the language of the application.

On Android, the JSON, Excel and CSV files are saved in `Download/Oxycash`.

## Imports

Imports are available on desktop.

| Import | Accepted input | Effect |
|---|---|---|
| JSON (Config, Import) | `.json` | A whole profile creates a new profile, other data goes into the selected year |
| Import a folder | Exported profile or year folder | A profile folder creates a new profile, a year folder goes into the selected profile and year |
| Excel (Config, Import) | `.xlsx` written by Oxycash | Shows the changes, then replaces the data of the displayed year once confirmed |
| Import a bank statement | `.csv`, `.ofx`, `.qfx`, `.xlsx`, `.xlsm` | Files each operation in its month, ignoring those already imported |
| Import (Debts, Savings) | `.json` | The debts or the savings |

For a bank statement in table form, the date, label and amount (or debit and credit) columns can be chosen. An expense pays a planned line with the same amount and a similar name, otherwise it is added to the variable costs.

For the Excel reimport, keep the sheets and their columns. The `Σ` sheets are computed and are not read back.

## Data storage and synchronization

Data is stored locally as JSON files. On Windows and Linux the default folder is `oxycash` in your Documents, and it can be changed in Config.

Synchronization is optional: Nextcloud, WebDAV (including a second server), Dropbox, OneDrive and Google Drive. Plain HTTP is refused, except on the local machine.

## Rates

Rates are daily reference rates from [Frankfurter](https://frankfurter.dev), downloaded when the tab is opened and kept for offline use. The currency of the settings must be a currency code or one of `$`, `€`, `£`, `¥`. The holdings are saved and synchronized with the profile; they are not part of the Excel and CSV files.

## Security

The optional master password locks the application and encrypts the local data files. A forgotten password makes them unreadable. Cloud files, exports and the log are not encrypted.

To report a vulnerability, see [SECURITY.md](SECURITY.md). For privacy, see [PRIVACY.md](PRIVACY.md).
