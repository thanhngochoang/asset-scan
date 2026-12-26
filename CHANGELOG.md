# Changelog

Versions follow [Semantic Versioning](https://semver.org).

## 3.0.0 - 2026-12-26

- Computers send one Excel file per run, `<computer>_<time>.xlsx`, instead of two
  CSV files. `format=csv` in `AssetScan.ini` brings the CSV files back.
- Column names are English by default. `headers=japanese` brings the earlier ones
  back.
- AssetScan Console reads Excel and CSV files. Update it before the computers,
  because earlier versions do not see the Excel files.

## 2.0.1 - 2026-12-25

- First release with ready-made packages. They include the licenses of all
  libraries and no longer contain folder names of the computer that built them.

## 2.0.0 - 2026-12-25

First public release.

- AssetScan for Windows and macOS: collects hardware, software and updates, sends
  them to a shared folder, and can do so every day.
- AssetScan Console for Windows and macOS: lists computers and software, searches
  the network for computers without AssetScan, exports Excel and HTML reports.
