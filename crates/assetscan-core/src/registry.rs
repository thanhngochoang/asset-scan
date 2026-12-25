//! The view of the Windows registry that the collection rules need.

use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Hive {
    LocalMachine,
    /// A loaded user hive (`HKEY_USERS\<SID>`).
    User(String),
}

/// Which side of the WOW64 redirection to read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum View {
    Bits32,
    Bits64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    /// `REG_SZ`, or `REG_EXPAND_SZ` with its variables already expanded.
    Text(String),
    MultiText(Vec<String>),
    Dword(u32),
    Qword(u64),
    Binary(Vec<u8>),
}

impl Value {
    /// The content of a non-empty text value.
    pub fn as_text(&self) -> Option<&str> {
        match self {
            Self::Text(text) if !text.is_empty() => Some(text),
            _ => None,
        }
    }

    /// Whether the value holds anything, counting a numeric zero as nothing.
    pub fn is_filled(&self) -> bool {
        match self {
            Self::Text(text) => !text.is_empty(),
            Self::MultiText(lines) => lines.iter().any(|line| !line.is_empty()),
            Self::Dword(number) => *number != 0,
            Self::Qword(number) => *number != 0,
            Self::Binary(bytes) => !bytes.is_empty(),
        }
    }
}

/// Key paths and value names are case-insensitive, as on Windows.
pub trait Registry {
    fn key_exists(&self, hive: &Hive, view: View, path: &str) -> bool;

    /// Names of the direct subkeys; empty when the key cannot be read.
    fn subkeys(&self, hive: &Hive, view: View, path: &str) -> Vec<String>;

    fn value(&self, hive: &Hive, view: View, path: &str, name: &str) -> Option<Value>;

    /// Resolves an indirect string such as `@shell32.dll,-123`.
    fn localized(&self, reference: &str) -> Option<String>;
}

type Key = (Hive, View, String);

/// An in-memory registry for tests.
#[derive(Debug, Default)]
pub struct MemoryRegistry {
    keys: BTreeMap<Key, (String, BTreeMap<String, Value>)>,
    localized: BTreeMap<String, String>,
}

impl MemoryRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn key(
        mut self,
        hive: Hive,
        view: View,
        path: &str,
        values: impl IntoIterator<Item = (&'static str, Value)>,
    ) -> Self {
        let values = values
            .into_iter()
            .map(|(name, value)| (name.to_lowercase(), value))
            .collect();
        self.keys
            .insert((hive, view, path.to_lowercase()), (path.to_owned(), values));
        self
    }

    pub fn with_localized(mut self, reference: &str, text: &str) -> Self {
        self.localized.insert(reference.to_owned(), text.to_owned());
        self
    }
}

impl Registry for MemoryRegistry {
    fn key_exists(&self, hive: &Hive, view: View, path: &str) -> bool {
        self.keys
            .contains_key(&(hive.clone(), view, path.to_lowercase()))
    }

    fn subkeys(&self, hive: &Hive, view: View, path: &str) -> Vec<String> {
        let prefix_len = path.len() + 1;
        let prefix = format!("{}\\", path.to_lowercase());
        self.keys
            .iter()
            .filter(|((h, v, p), _)| h == hive && *v == view && p.starts_with(&prefix))
            .map(|(_, (original, _))| &original[prefix_len..])
            .filter(|name| !name.contains('\\'))
            .map(str::to_owned)
            .collect()
    }

    fn value(&self, hive: &Hive, view: View, path: &str, name: &str) -> Option<Value> {
        let (_, values) = self.keys.get(&(hive.clone(), view, path.to_lowercase()))?;
        values.get(&name.to_lowercase()).cloned()
    }

    fn localized(&self, reference: &str) -> Option<String> {
        self.localized.get(reference).cloned()
    }
}
