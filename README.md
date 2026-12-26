# AssetScan

Know which computers are on your network and what is installed on them.
AssetScan is a free inventory tool for Windows and macOS, written in Rust. It
needs no server and no database, only a shared folder.

```
AssetScan on every computer ──► shared folder ──► AssetScan Console
                                                  + searches the network
```

| Program | For | What it does |
|---|---|---|
| **AssetScan** | Every computer | Collects hardware, software and updates, and sends them once or every day |
| **AssetScan Console** | The administrator | Lists computers and software, finds devices without AssetScan, exports Excel and HTML reports |

## Getting started

1. Download the programs from
   [Releases](https://github.com/thanhngochoang/asset-scan/releases) or
   [build](#build) them. They are not signed, so Windows and macOS warn when you
   first open them; [docs/deployment.md](docs/deployment.md) explains what to do.
2. Create a shared folder that the computers can write to.
3. Open **AssetScan** on each computer, enter its number, choose the folder and
   press *Send*. *Turn on…* repeats this every day.
4. Open **AssetScan Console** and choose the same folder.

[docs/deployment.md](docs/deployment.md) covers permissions, settings and
installing on many computers.

## Supported systems

| System | State |
|---|---|
| macOS 11 or later, Apple silicon | Tried on one Mac. The daily run and writing to an SMB share still need testing |
| Windows 10, 11, Server 2016 or later, 64-bit | Tried with Wine only. Reports from real computers are welcome |

## Privacy

An inventory contains the user name, computer name, serial number, IP and MAC
address, and the installed software. It goes to the folder you choose and
nowhere else. Tell the people whose computers you list, and let only
administrators read the folder.

The network search opens connections to common ports. Use it only on networks
that you manage.

## Build

You need a Mac with [rustup](https://rustup.rs). For the Windows programs, also:

```sh
rustup target add x86_64-pc-windows-gnu
brew install mingw-w64
```

This puts the programs for both systems into `dist/`:

```sh
packaging/build.sh
```

## Development

| Crate | Content |
|---|---|
| `assetscan-core` | Rules, settings, reading and writing the inventory files |
| `assetscan-agent` | Collects on Windows and macOS; the command line program |
| `assetscan-app` | The window of AssetScan |
| `assetscan-console` | AssetScan Console |
| `assetscan-ui` | Look shared by both windows |

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

Issues and pull requests are welcome. Do not attach real inventories, because
they contain personal data.

## Versions

The version is set once, in the `[workspace.package]` section of `Cargo.toml`.
The programs (`--version`), reports and packages take it from there. To release:

1. Change the version and add an entry to [CHANGELOG.md](CHANGELOG.md).
2. Run the checks above and `packaging/build.sh`.
3. Commit, then `git tag v<version>` and push the tag.
4. Create a GitHub release for the tag with the ZIP files and `SHA256SUMS.txt`
   from `dist/`.

## License

[MIT](LICENSE)
