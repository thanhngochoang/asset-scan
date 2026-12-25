//! Finds installed software and MSI patches in the registry.

use crate::compare::fold;
use crate::model::{Patch, Software};
use crate::registry::{Hive, Registry, Value, View};

const UNINSTALL: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
const MACHINE_PRODUCTS: &str = r"SOFTWARE\Classes\Installer\Products";
const USER_PRODUCTS: &str = r"Software\Microsoft\Installer\Products";
const INSTALLER_USER_DATA: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Installer\UserData";
/// Installer data of per-machine products is stored under the SYSTEM account.
const SYSTEM_SID: &str = "S-1-5-18";
/// Name for an MSI patch that does not carry one.
const UNNAMED_PATCH: &str = "Update Program";
/// [`Patch::parent`] of Windows updates.
pub const WINDOWS: &str = "Microsoft Windows";

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Found {
    pub software: Vec<Software>,
    pub patches: Vec<Patch>,
}

/// Reads the `Uninstall` keys of the machine and of the given users.
pub fn collect(registry: &impl Registry, is_64bit_windows: bool, user_sids: &[String]) -> Found {
    let native = if is_64bit_windows {
        View::Bits64
    } else {
        View::Bits32
    };
    let mut scan = Scan {
        registry,
        native,
        user_sids,
        found: Found::default(),
    };
    scan.uninstall_key(&Hive::LocalMachine, View::Bits32, "32bit/HKLM");
    for sid in user_sids {
        // Per-user software keys are shared by both views.
        let scope = if is_64bit_windows {
            "64bit/HKCU"
        } else {
            "32bit/HKCU"
        };
        scan.uninstall_key(&Hive::User(sid.clone()), native, scope);
    }
    if is_64bit_windows {
        scan.uninstall_key(&Hive::LocalMachine, View::Bits64, "64bit/HKLM");
    }
    scan.found
}

/// Turns the `HotFixID` / `ServicePackInEffect` pairs of
/// `Win32_QuickFixEngineering` into patches of Windows.
pub fn windows_hotfixes<'a>(rows: impl IntoIterator<Item = (&'a str, &'a str)>) -> Vec<Patch> {
    rows.into_iter()
        .map(|(id, service_pack)| if id == "File 1" { service_pack } else { id })
        .filter(|name| !name.is_empty())
        .map(|name| Patch {
            name: name.to_owned(),
            parent: WINDOWS.to_owned(),
            ..Patch::default()
        })
        .collect()
}

pub fn sort_software(software: &mut [Software]) {
    software.sort_by_cached_key(|item| fold(&item.name));
}

pub fn sort_patches(patches: &mut [Patch]) {
    patches.sort_by_cached_key(patch_identity);
}

/// What identifies a patch from one run to the next.
pub fn patch_identity(patch: &Patch) -> String {
    fold(&format!("{}{}", patch.parent, patch.name))
}

struct Scan<'a, R> {
    registry: &'a R,
    native: View,
    user_sids: &'a [String],
    found: Found,
}

struct Entry<'a> {
    hive: &'a Hive,
    view: View,
    scope: &'a str,
    key_name: String,
    path: String,
    vendor: String,
    version: String,
}

impl<R: Registry> Scan<'_, R> {
    fn uninstall_key(&mut self, hive: &Hive, view: View, scope: &str) {
        for key_name in self.registry.subkeys(hive, view, UNINSTALL) {
            let path = format!(r"{UNINSTALL}\{key_name}");
            let text = |name| self.text(hive, view, &path, name).unwrap_or_default();
            let entry = Entry {
                hive,
                view,
                scope,
                vendor: text("Publisher"),
                version: text("DisplayVersion"),
                key_name,
                path,
            };
            self.entry(&entry);
        }
    }

    fn entry(&mut self, entry: &Entry) {
        if self.entry_value(entry, "SystemComponent") == Some(Value::Dword(1)) {
            return;
        }
        if self.entry_value(entry, "WindowsInstaller") == Some(Value::Dword(1)) {
            if self.msi_product(entry) {
                return;
            }
        } else if self.entry_text(entry, "UninstallString").is_none() {
            return;
        }

        if let Some(parent_key) = self.entry_value(entry, "ParentKeyName") {
            if parent_key.is_filled() {
                if let Some(name) = self.entry_text(entry, "DisplayName") {
                    let parent = self
                        .entry_text(entry, "ParentDisplayName")
                        .unwrap_or_default();
                    self.push_patch(entry, name, parent);
                }
                return;
            }
            if is_kb_key(&entry.key_name) {
                return;
            }
        }

        // The reference makes Windows open the named file. A user could point it
        // at any server, so only references written by administrators count.
        let name = Some(entry)
            .filter(|entry| *entry.hive == Hive::LocalMachine)
            .and_then(|entry| self.entry_text(entry, "DisplayName_Localized"))
            .and_then(|reference| self.registry.localized(&reference))
            .filter(|name| !name.is_empty())
            .or_else(|| self.entry_text(entry, "DisplayName"));
        if let Some(name) = name {
            self.push_software(entry, name);
        }
    }

    /// Records the MSI product behind an entry; false when there is none.
    fn msi_product(&mut self, entry: &Entry) -> bool {
        let Some(code) = packed_product_code(&entry.key_name) else {
            return false;
        };
        let user_places: Vec<&str> = match entry.hive {
            Hive::User(sid) => vec![sid],
            Hive::LocalMachine => self.user_sids.iter().map(String::as_str).collect(),
        };
        let places = user_places
            .into_iter()
            .map(|sid| {
                let products = format!(r"{USER_PRODUCTS}\{code}");
                (Hive::User(sid.to_owned()), entry.view, products, sid)
            })
            .chain([(
                Hive::LocalMachine,
                self.native,
                format!(r"{MACHINE_PRODUCTS}\{code}"),
                SYSTEM_SID,
            )])
            .collect::<Vec<_>>();

        for (hive, view, product, owner_sid) in places {
            let Some(name) = self
                .registry
                .value(&hive, view, &product, "ProductName")
                .and_then(display_text)
            else {
                continue;
            };
            self.push_software(entry, name.clone());
            let patches = format!(r"{product}\Patches");
            if let Some(Value::MultiText(codes)) =
                self.registry.value(&hive, view, &patches, "Patches")
            {
                for patch_code in codes.iter().filter(|code| !code.is_empty()) {
                    self.msi_patch(entry, owner_sid, &code, patch_code, &name);
                }
            }
            return true;
        }
        false
    }

    fn msi_patch(
        &mut self,
        entry: &Entry,
        owner_sid: &str,
        code: &str,
        patch_code: &str,
        parent: &str,
    ) {
        let path =
            format!(r"{INSTALLER_USER_DATA}\{owner_sid}\Products\{code}\Patches\{patch_code}");
        let machine = Hive::LocalMachine;
        if !self.registry.key_exists(&machine, self.native, &path) {
            return;
        }
        let name = self
            .registry
            .value(&machine, self.native, &path, "DisplayName")
            .and_then(display_text)
            .unwrap_or_else(|| UNNAMED_PATCH.to_owned());
        self.push_patch(entry, name, parent.to_owned());
    }

    fn push_software(&mut self, entry: &Entry, name: String) {
        self.found.software.push(Software {
            name,
            vendor: entry.vendor.clone(),
            version: entry.version.clone(),
            scope: entry.scope.to_owned(),
            registry_key: entry.key_name.clone(),
            ..Software::default()
        });
    }

    fn push_patch(&mut self, entry: &Entry, name: String, parent: String) {
        self.found.patches.push(Patch {
            name,
            parent,
            vendor: entry.vendor.clone(),
            version: entry.version.clone(),
            ..Patch::default()
        });
    }

    fn entry_value(&self, entry: &Entry, name: &str) -> Option<Value> {
        self.registry
            .value(entry.hive, entry.view, &entry.path, name)
    }

    fn entry_text(&self, entry: &Entry, name: &str) -> Option<String> {
        self.text(entry.hive, entry.view, &entry.path, name)
    }

    fn text(&self, hive: &Hive, view: View, path: &str, name: &str) -> Option<String> {
        let value = self.registry.value(hive, view, path, name)?;
        value.as_text().map(str::to_owned)
    }
}

/// Installer names are occasionally stored as numbers.
fn display_text(value: Value) -> Option<String> {
    match value {
        Value::Text(text) => Some(text),
        Value::MultiText(lines) => Some(lines.join("\n")),
        Value::Dword(number) => Some(number.to_string()),
        Value::Qword(_) | Value::Binary(_) => None,
    }
    .filter(|text| !text.is_empty())
}

/// `KB` followed by six digits, the name of an old Windows update key.
fn is_kb_key(name: &str) -> bool {
    name.strip_prefix("KB")
        .is_some_and(|digits| digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_digit()))
}

/// Converts `{12345678-9ABC-DEF0-1234-56789ABCDEF0}` to the packed form that
/// Windows Installer uses as a key name.
fn packed_product_code(guid: &str) -> Option<String> {
    let inner = guid.strip_prefix('{')?.strip_suffix('}')?;
    let groups: Vec<&str> = inner.split('-').collect();
    let well_formed = groups.iter().map(|group| group.len()).eq([8, 4, 4, 4, 12])
        && groups
            .iter()
            .all(|group| group.bytes().all(|b| b.is_ascii_alphanumeric()));
    if !well_formed {
        return None;
    }
    let mut packed = String::with_capacity(32);
    for group in &groups[..3] {
        packed.extend(group.chars().rev());
    }
    for pair in [groups[3], groups[4]].concat().as_bytes().chunks(2) {
        packed.push(pair[1] as char);
        packed.push(pair[0] as char);
    }
    Some(packed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::MemoryRegistry;

    const GUID: &str = "{12345678-9ABC-DEF0-1234-56789ABCDEF0}";
    const PACKED: &str = "87654321CBA90FED21436587A9CBED0F";

    fn text(value: &str) -> Value {
        Value::Text(value.to_owned())
    }

    fn uninstall(name: &str) -> String {
        format!(r"{UNINSTALL}\{name}")
    }

    fn machine(name: &str, values: Vec<(&'static str, Value)>) -> MemoryRegistry {
        MemoryRegistry::new().key(Hive::LocalMachine, View::Bits64, &uninstall(name), values)
    }

    fn names(found: &Found) -> Vec<&str> {
        found.software.iter().map(|s| s.name.as_str()).collect()
    }

    fn packed() -> String {
        PACKED.to_owned()
    }

    #[test]
    fn packs_product_codes() {
        assert_eq!(packed_product_code(GUID), Some(packed()));
        assert_eq!(packed_product_code("7-Zip"), None);
        assert_eq!(packed_product_code("{1234}"), None);
        assert_eq!(
            packed_product_code("{é2345678-9ABC-DEF0-1234-56789ABCDEF}"),
            None
        );
    }

    #[test]
    fn lists_an_ordinary_program() {
        let registry = machine(
            "7-Zip",
            vec![
                ("DisplayName", text("7-Zip 21.07 (x64)")),
                ("Publisher", text("Igor Pavlov")),
                ("DisplayVersion", text("21.07")),
                ("UninstallString", text("uninstall.exe")),
            ],
        );
        let found = collect(&registry, true, &[]);
        assert_eq!(
            found.software,
            [Software {
                name: "7-Zip 21.07 (x64)".into(),
                vendor: "Igor Pavlov".into(),
                version: "21.07".into(),
                scope: "64bit/HKLM".into(),
                registry_key: "7-Zip".into(),
                change: Default::default(),
            }]
        );
    }

    #[test]
    fn skips_system_components_and_entries_without_uninstaller() {
        let registry = machine(
            "Hidden",
            vec![
                ("DisplayName", text("Hidden")),
                ("UninstallString", text("x")),
                ("SystemComponent", Value::Dword(1)),
            ],
        )
        .key(
            Hive::LocalMachine,
            View::Bits64,
            &uninstall("NoUninstaller"),
            [("DisplayName", text("No uninstaller"))],
        );
        assert_eq!(collect(&registry, true, &[]), Found::default());
    }

    #[test]
    fn reads_all_scopes_once() {
        let entry =
            |name: &'static str| [("DisplayName", text(name)), ("UninstallString", text("x"))];
        let user = Hive::User("S-1-5-21-1".into());
        let registry = MemoryRegistry::new()
            .key(
                Hive::LocalMachine,
                View::Bits32,
                &uninstall("a"),
                entry("Old"),
            )
            .key(
                Hive::LocalMachine,
                View::Bits64,
                &uninstall("b"),
                entry("New"),
            )
            .key(user, View::Bits64, &uninstall("c"), entry("Mine"));
        let found = collect(&registry, true, &["S-1-5-21-1".into()]);
        assert_eq!(names(&found), ["Old", "Mine", "New"]);
    }

    #[test]
    fn prefers_the_installer_product_name_and_lists_its_patches() {
        let product = format!(r"{MACHINE_PRODUCTS}\{}", packed());
        let patch = |code: &str| {
            format!(
                r"{INSTALLER_USER_DATA}\{SYSTEM_SID}\Products\{}\Patches\{code}",
                packed()
            )
        };
        let registry = machine(
            GUID,
            vec![
                ("WindowsInstaller", Value::Dword(1)),
                ("DisplayName", text("Display name")),
                ("Publisher", text("Vendor")),
                ("DisplayVersion", text("1.0")),
            ],
        )
        .key(
            Hive::LocalMachine,
            View::Bits64,
            &product,
            [("ProductName", text("Product name"))],
        )
        .key(
            Hive::LocalMachine,
            View::Bits64,
            &format!(r"{product}\Patches"),
            [(
                "Patches",
                Value::MultiText(vec!["P1".into(), "P2".into(), "Missing".into(), "".into()]),
            )],
        )
        .key(
            Hive::LocalMachine,
            View::Bits64,
            &patch("P1"),
            [("DisplayName", text("KB2565063"))],
        )
        .key(Hive::LocalMachine, View::Bits64, &patch("P2"), []);

        let found = collect(&registry, true, &[]);
        assert_eq!(names(&found), ["Product name"]);
        let patches: Vec<_> = found
            .patches
            .iter()
            .map(|p| (p.name.as_str(), p.parent.as_str(), p.version.as_str()))
            .collect();
        assert_eq!(
            patches,
            [
                ("KB2565063", "Product name", "1.0"),
                ("Update Program", "Product name", "1.0"),
            ]
        );
    }

    #[test]
    fn falls_back_to_the_display_name_of_an_unknown_msi_product() {
        let registry = machine(
            GUID,
            vec![
                ("WindowsInstaller", Value::Dword(1)),
                ("DisplayName", text("Display name")),
            ],
        );
        assert_eq!(names(&collect(&registry, true, &[])), ["Display name"]);
    }

    #[test]
    fn treats_entries_with_a_parent_as_patches() {
        let registry = machine(
            "KB968369",
            vec![
                ("DisplayName", text("Service Pack 1")),
                ("ParentKeyName", text("SQL")),
                ("ParentDisplayName", text("SQL Server 2008")),
                ("UninstallString", text("x")),
            ],
        );
        let found = collect(&registry, true, &[]);
        assert!(found.software.is_empty());
        assert_eq!(found.patches[0].name, "Service Pack 1");
        assert_eq!(found.patches[0].parent, "SQL Server 2008");
    }

    #[test]
    fn skips_update_keys_with_an_empty_parent() {
        let values = || {
            vec![
                ("DisplayName", text("Something")),
                ("ParentKeyName", text("")),
                ("UninstallString", text("x")),
            ]
        };
        assert!(
            collect(&machine("KB123456", values()), true, &[])
                .software
                .is_empty()
        );
        assert_eq!(
            collect(&machine("App", values()), true, &[]).software.len(),
            1
        );
    }

    #[test]
    fn uses_the_localized_name_when_it_resolves() {
        let registry = || {
            machine(
                "App",
                vec![
                    ("DisplayName", text("Plain")),
                    ("DisplayName_Localized", text("@app.dll,-1")),
                    ("UninstallString", text("x")),
                ],
            )
        };
        let resolved = registry().with_localized("@app.dll,-1", "Localized");
        assert_eq!(names(&collect(&resolved, true, &[])), ["Localized"]);
        assert_eq!(names(&collect(&registry(), true, &[])), ["Plain"]);
    }

    #[test]
    fn never_resolves_references_from_user_hives() {
        let registry = MemoryRegistry::new()
            .key(
                Hive::User("S-1".into()),
                View::Bits64,
                &uninstall("App"),
                [
                    ("DisplayName", text("Plain")),
                    ("DisplayName_Localized", text(r"@\\evil\a.dll,-1")),
                    ("UninstallString", text("x")),
                ],
            )
            .with_localized(r"@\\evil\a.dll,-1", "Localized");
        assert_eq!(names(&collect(&registry, true, &["S-1".into()])), ["Plain"]);
    }

    #[test]
    fn reads_windows_hotfixes() {
        let patches = windows_hotfixes([("KB5003791", ""), ("File 1", "SP1"), ("File 1", "")]);
        let names: Vec<_> = patches.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["KB5003791", "SP1"]);
        assert_eq!(patches[0].parent, "Microsoft Windows");
    }
}
