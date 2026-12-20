## Roadmap

### 🟢 IN PROGRESS
#### feat:
- Budget / Accounting mode per profile, chosen at profile creation and switchable without data loss
- Accounting mode: invoices tab with paid, partial and overdue statuses, reusing the receivables engine
- Accounting mode: journal tab, a searchable list of every entry of the year with income and expense totals
- Accounting mode: budget and VAT rate per category, with a per-line VAT override
- Accounting mode: Excel report of the year (summary, categories against budget, quarterly VAT, invoices)
- Accounting mode: unpaid invoices that are due or overdue join the daily reminder

### 🟡 NEXT
#### chore:
- WinGet release
#### feat:
- Fiscal year that does not start in January for the budget report
- PDF report export (income statement, per-category detail, cash report)
- Import from CSV, OFX and XLSX, and export to CSV and OFX
- Shares tracking
- Accounting mode: attachments on entries (receipts, scans, photos)

### 🔵 LATER
#### feat:
- Accounting mode: suppliers and customers (payables and receivables)
- Accounting mode: roles and permissions (treasurer, read-only, auditor) with an audit log
- Accounting mode: period closing (lock a month or a fiscal year)
- Accounting mode: multiple accounts and cash registers with transfers between them
- Accounting mode: projects and cost centers (grants, restricted funds, clients)
- Accounting mode: members and dues tracking for associations (dues, donations, reminders)
- Accounting mode: camt.053 import for bank reconciliation
#### ci:
- Automate WinGet updates through CI
#### chore:
- Add languages: Arabic, Egyptian Arabic, Iranian Persian, Urdu
