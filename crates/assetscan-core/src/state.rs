//! What was reported last time, kept to recognise changes.

use std::fs;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::export::write_atomically;
use crate::model::{Hardware, Inventory, Patch, Registration, Software};

const FILE_NAME: &str = "state.json";
const FORMAT: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    format: u32,
    pub registration: Registration,
    pub hardware: Hardware,
    pub software: Vec<Software>,
    pub patches: Vec<Patch>,
}

#[derive(Debug, thiserror::Error)]
pub enum StateError {
    #[error("cannot access the saved state: {0}")]
    Io(#[from] io::Error),
    #[error("the saved state is damaged: {0}")]
    Damaged(#[from] serde_json::Error),
    #[error("the saved state has the unknown format {0}")]
    UnknownFormat(u32),
}

impl State {
    pub fn of(inventory: &Inventory) -> Self {
        Self {
            format: FORMAT,
            registration: inventory.registration.clone(),
            hardware: inventory.hardware.clone(),
            software: inventory.software.clone(),
            patches: inventory.patches.clone(),
        }
    }

    /// Returns `None` when this computer has not been inventoried before.
    pub fn load(folder: &Path) -> Result<Option<Self>, StateError> {
        let bytes = match fs::read(folder.join(FILE_NAME)) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let state: Self = serde_json::from_slice(&bytes)?;
        if state.format != FORMAT {
            return Err(StateError::UnknownFormat(state.format));
        }
        Ok(Some(state))
    }

    pub fn save(&self, folder: &Path) -> Result<(), StateError> {
        fs::create_dir_all(folder)?;
        write_atomically(&folder.join(FILE_NAME), &serde_json::to_vec(self)?)?;
        Ok(())
    }
}
