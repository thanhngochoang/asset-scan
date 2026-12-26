# Deploying AssetScan

```
AssetScan on every computer ──► \\server\inventory ──► AssetScan Console
                                                      + searches the network
```

## 1. Shared folder

Create a share such as `\\server\inventory`. It will hold user names, IP addresses
and the software of every computer, so only administrators should read it.

| Who | Permission |
|---|---|
| `Domain Computers` | Create files (the daily task on Windows runs as the computer) |
| `Domain Users` | Create files (people who press *Send*, and all Macs) |
| `CREATOR OWNER` | Modify (AssetScan writes a `.tmp` file and then renames it) |
| Administrators who use AssetScan Console | Read |

Every run adds one Excel file named after the computer,
`<computer>_<time>.xlsx`, with the sheets *Hardware* and *Software*. AssetScan does
not delete old files.

Programs that import CSV files can get them instead: set `format=csv` in
`AssetScan.ini`. Every run then adds `<computer>_HW_<time>.csv` (hardware) and
`<computer>_SW_<time>.csv` (software). AssetScan Console reads both kinds.

## 2. Settings

Rename `AssetScan.sample.ini` to `AssetScan.ini`, enter the share as `path` and keep it next
to the program (on a Mac next to `AssetScan.app`). Without this file, people choose
the folder in the window.

An optional `default.csv` in the same place assigns management numbers:

```
serial,computer name,IP address,MAC address,number,input 1,…,input 6
```

Empty identifiers match every computer; at least one has to be filled in. People
cannot change assigned values in the window.

If an earlier tool left `.dat` files with the number on the computers, name their
folder as `previous_data` in `[input]`, and nobody has to type it again.

## 3. Windows

Requires Windows 10, 11 or Server 2016 and later, 64-bit.

**One computer:** open `AssetScan.exe`, enter the number, press *Send*, then
*Turn on…* next to *Every day*. Windows asks for an administrator.

**Many computers:** run this once as administrator or SYSTEM, for example from a
computer startup script or Intune:

```bat
\\server\install\assetscan-agent.exe install /ini \\server\install\AssetScan.ini
```

It copies the programs to `C:\Program Files\AssetScan Agent` and creates the task
*AssetScan Agent*. Run it again to update. `assetscan-agent uninstall` removes the task and
the programs but keeps settings and data.

- **Without a domain**, the task usually cannot reach a share. Start
  `assetscan-agent /silent` from a logon script instead.
- The programs are not signed. SmartScreen may warn when they were downloaded;
  a copy from the share or a deployment tool avoids this.
- `program` and `opatch_check` in `AssetScan.ini` start other programs. The task
  ignores them unless `AssetScan.ini` is in Program Files, where `install` puts it.
- Software installed for one user is only visible while that user is signed in.
  It is flagged `ADD` when it appears again.

## 4. macOS

Requires macOS 11 or later on Apple silicon.

1. Copy `AssetScan.app` to *Applications*, with `AssetScan.ini` next to it.
2. Open it. The app has no Apple certificate, so the first start needs
   *System Settings > Privacy & Security > Open Anyway*.
3. Enter the number and press *Send*. macOS asks for the password of the share;
   save it in the keychain.
4. Press *Turn on…* next to *Every day*. macOS may ask whether `assetscan-agent` may
   use network volumes. Allow it.

If files keep waiting, check *System Settings > Privacy & Security > Files and
Folders* and turn on *Network Volumes* for AssetScan and assetscan-agent.

- The daily run belongs to the user who turned it on, because macOS connects
  shares for one user. It also runs after signing in.
- `AssetScan.ini` for all users of a Mac can be in `/Library/Application Support/AssetScan Agent`.
- Apps in *Applications* are listed, but not the parts of macOS, command line
  tools or Homebrew packages. The vendor of App Store apps is not known.

To avoid the warnings on many Macs, sign with a Developer ID certificate
(`SIGN_AS="Developer ID Application: …" packaging/build.sh`) and have Apple
notarize the result. That needs a paid Apple developer account.

## 5. AssetScan Console

Open it and choose the shared folder.

| Tab | Shows |
|---|---|
| Computers | Newest inventory of every computer |
| Software | Every program, its versions and the computers that have it |
| Network | Devices that answer now, compared with the inventories |

Status in *Network*:

| Status | Meaning |
|---|---|
| Covered | Sent an inventory recently |
| Stale | Its inventory is older than 7 days (see *Settings*) |
| No agent | Never sent one. Install AssetScan, or ignore it if it is a printer, phone or router |
| Not seen | Sent an inventory but does not answer now |

The search opens and closes connections to ten common ports and asks for the
name of each device. It does not sign in anywhere. Search only networks that you
manage, and tell whoever watches the network, because it can look like a port
scan. Devices behind a router that block everything are not found, and their MAC
address is unknown.

*Export report…* writes `report.xlsx`, with a sheet for computers, software, every
installation and the network, and `report.html` for a browser.

Reports without the window, for example from a scheduled task:

```bat
"AssetScan Console.exe" report --inbox \\server\inventory --out D:\report
"AssetScan Console.exe" scan --inbox \\server\inventory --range 192.168.1.0/24 --out D:\report
```

On a Mac the program is `AssetScan Console.app/Contents/MacOS/AssetScan-Console`.

## 6. When something is missing

| | Settings, state, waiting files and `last-run.log` |
|---|---|
| Daily task on Windows | `C:\ProgramData\AssetScan Agent` |
| Person on Windows | `%LOCALAPPDATA%\AssetScan Agent` |
| Mac | `~/Library/Application Support/AssetScan Agent` |

Run `assetscan-agent /silent` in a terminal to see all messages. On a Mac it is
`AssetScan.app/Contents/MacOS/assetscan-agent`.

Exit codes: 0 done, 1 failed, 2 wrong usage, 3 collected but not delivered yet.
Files that could not be delivered are sent by the next run.
