//! Vaults and their lifecycle. See `docs/05-admin-plane.md` §7.1.

use uuid::Uuid;

/// Vault lifecycle state; the reconciler drives transitions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VaultState {
    Provisioning,
    Ready,
    Disabled,
    Resetting,
    Deleting,
}

impl VaultState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Provisioning => "provisioning",
            Self::Ready => "ready",
            Self::Disabled => "disabled",
            Self::Resetting => "resetting",
            Self::Deleting => "deleting",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "provisioning" => Some(Self::Provisioning),
            "ready" => Some(Self::Ready),
            "disabled" => Some(Self::Disabled),
            "resetting" => Some(Self::Resetting),
            "deleting" => Some(Self::Deleting),
            _ => None,
        }
    }

    /// Only ready vaults accept sync traffic.
    pub fn accepts_sync(self) -> bool {
        self == Self::Ready
    }
}

/// CouchDB database name for a vault: `v_` + the vault ID without hyphens.
/// Always a valid CouchDB name (lowercase letter first, then `[a-z0-9_]`).
pub fn couch_db_name(vault_id: Uuid) -> String {
    format!("v_{}", vault_id.simple())
}

/// CouchDB user name for a storage account: `sa_` + 16 hex characters.
pub fn storage_account_username(random: [u8; 8]) -> String {
    let mut name = String::with_capacity(19);
    name.push_str("sa_");
    for byte in random {
        name.push_str(&format!("{byte:02x}"));
    }
    name
}

/// Associated data binding a sealed storage-account password to its row.
pub fn storage_account_aad(account_id: &str) -> String {
    format!("storage_account:{account_id}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_round_trips() {
        for state in [
            VaultState::Provisioning,
            VaultState::Ready,
            VaultState::Disabled,
            VaultState::Resetting,
            VaultState::Deleting,
        ] {
            assert_eq!(VaultState::parse(state.as_str()), Some(state));
        }
        assert!(VaultState::Ready.accepts_sync());
        assert!(!VaultState::Provisioning.accepts_sync());
    }

    #[test]
    fn couch_names() {
        let id = Uuid::parse_str("0193c7a2-1b2c-7d3e-8f40-123456789abc").unwrap();
        assert_eq!(couch_db_name(id), "v_0193c7a21b2c7d3e8f40123456789abc");
        assert_eq!(storage_account_username([0xab; 8]), "sa_abababababababab");
    }
}
