//! Vote state deserialization helper.
//!
//! Inlined from jito-programs to avoid a separate crate.

use anchor_lang::{
    error::ErrorCode::{AccountDidNotDeserialize, ConstraintOwner},
    prelude::{AccountInfo, Pubkey, Result},
};

pub struct VoteState;

impl VoteState {
    /// Deserializes the node pubkey (validator identity) from a vote account.
    ///
    /// The vote account data layout has:
    /// - First 4 bytes: enumeration type
    /// - Next 32 bytes: node pubkey (validator identity)
    pub fn deserialize_node_pubkey(account_info: &AccountInfo) -> Result<Pubkey> {
        if *account_info.owner != solana_sdk_ids::vote::id() {
            return Err(ConstraintOwner.into());
        }

        let data = account_info.data.borrow();
        if data.len() < 36 {
            return Err(AccountDidNotDeserialize.into());
        }

        let node_pubkey_bytes: [u8; 32] =
            data[4..36].try_into().map_err(|_| AccountDidNotDeserialize)?;

        Ok(Pubkey::from(node_pubkey_bytes))
    }
}
