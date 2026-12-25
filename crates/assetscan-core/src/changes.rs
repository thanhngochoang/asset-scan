//! Compares a run with the previous one.

use std::collections::{HashMap, HashSet};

use crate::model::{ChangeFlag, Inventory};
use crate::software::patch_identity;
use crate::state::State;

/// Sets the change flags. The first run has nothing to compare with and
/// therefore reports no changes.
pub fn mark(inventory: &mut Inventory, previous: Option<&State>) {
    let Some(previous) = previous else {
        inventory.hardware_change = ChangeFlag::None;
        inventory
            .software
            .iter_mut()
            .for_each(|s| s.change = ChangeFlag::None);
        inventory
            .patches
            .iter_mut()
            .for_each(|p| p.change = ChangeFlag::None);
        return;
    };

    let hardware_is_same =
        inventory.hardware == previous.hardware && inventory.registration == previous.registration;
    inventory.hardware_change = if hardware_is_same {
        ChangeFlag::None
    } else {
        ChangeFlag::Update
    };

    let mut known: HashMap<(&str, &str), HashSet<&str>> = HashMap::new();
    for old in &previous.software {
        known
            .entry((&old.scope, &old.registry_key))
            .or_default()
            .insert(&old.name);
    }
    for item in &mut inventory.software {
        let names = known.get(&(item.scope.as_str(), item.registry_key.as_str()));
        item.change = match names {
            None => ChangeFlag::Add,
            Some(names) if names.contains(item.name.as_str()) => ChangeFlag::None,
            Some(_) => ChangeFlag::Update,
        };
    }

    let known: HashSet<String> = previous.patches.iter().map(patch_identity).collect();
    for patch in &mut inventory.patches {
        patch.change = if known.contains(&patch_identity(patch)) {
            ChangeFlag::None
        } else {
            ChangeFlag::Add
        };
    }
}
