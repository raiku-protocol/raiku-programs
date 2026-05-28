//! Account state definitions for the tip-distribution program.

use anchor_lang::prelude::*;

use crate::ErrorCode::{AccountValidationFailure, ArithmeticError, InsufficientFunds};

/// Singleton configuration account for the tip distribution program.
#[account]
#[derive(Default, InitSpace)]
pub struct Config {
    /// Account with authority over this PDA.
    pub authority: Pubkey,

    /// We want to expire funds after some time so that validators can be refunded the rent.
    /// Expired funds will get transferred to this account.
    pub expired_funds_account: Pubkey,

    /// Specifies the number of epochs a merkle root is valid for before expiring.
    pub num_epochs_valid: u64,

    /// The maximum commission a validator can set on their distribution account.
    pub max_validator_commission_bps: u16,
}

impl Config {
    pub const SEED: &'static [u8] = b"CONFIG_ACCOUNT";

    pub fn validate(&self) -> Result<()> {
        const MAX_NUM_EPOCHS_VALID: u64 = 10;
        const MAX_VALIDATOR_COMMISSION_BPS: u16 = 10000;

        if self.num_epochs_valid == 0 || self.num_epochs_valid > MAX_NUM_EPOCHS_VALID {
            return Err(AccountValidationFailure.into());
        }

        if self.max_validator_commission_bps > MAX_VALIDATOR_COMMISSION_BPS {
            return Err(AccountValidationFailure.into());
        }

        let default_pubkey = Pubkey::default();
        if self.expired_funds_account == default_pubkey || self.authority == default_pubkey {
            return Err(AccountValidationFailure.into());
        }

        Ok(())
    }
}

/// The account that validators register as **tip_receiver** with the tip-payment program.
/// Created per-validator, per-epoch.
#[account]
#[derive(Default, InitSpace)]
pub struct TipDistributionAccount {
    /// The validator's vote account, also the recipient of remaining lamports
    /// upon closing this account.
    pub validator_vote_account: Pubkey,

    /// The only account authorized to upload a merkle-root for this account.
    pub merkle_root_upload_authority: Pubkey,

    /// The merkle root used to verify user claims from this account.
    pub merkle_root: Option<MerkleRoot>,

    /// Epoch for which this account was created.
    pub epoch_created_at: u64,

    /// The commission basis points this validator charges.
    pub validator_commission_bps: u16,

    /// The epoch (up to and including) that tip funds can be claimed.
    pub expires_at: u64,

    /// The bump used to generate this account.
    pub bump: u8,
}

impl TipDistributionAccount {
    pub const SEED: &'static [u8] = b"TIP_DISTRIBUTION_ACCOUNT";

    pub fn validate(&self) -> Result<()> {
        let default_pubkey = Pubkey::default();
        if self.validator_vote_account == default_pubkey ||
            self.merkle_root_upload_authority == default_pubkey
        {
            return Err(AccountValidationFailure.into());
        }

        Ok(())
    }

    /// Claims all expired funds from the TipDistributionAccount, leaving only rent-exempt minimum.
    pub fn claim_expired(from: AccountInfo, to: AccountInfo) -> Result<u64> {
        let rent = Rent::get()?;
        let min_rent_lamports = rent.minimum_balance(from.data_len());

        let amount = from.lamports().checked_sub(min_rent_lamports).ok_or(ArithmeticError)?;
        Self::transfer_lamports(from, to, amount)?;

        Ok(amount)
    }

    /// Transfers `amount` lamports out while guaranteeing the account keeps its
    /// rent-exempt minimum. Used by `claim` so a claim can never drain the TDA
    /// below rent exemption (or to exactly zero, which would close the account).
    pub fn claim_funds(from: AccountInfo, to: AccountInfo, amount: u64) -> Result<()> {
        let rent = Rent::get()?;
        let min_rent_lamports = rent.minimum_balance(from.data_len());

        let remaining = from.lamports().checked_sub(amount).ok_or(ArithmeticError)?;
        if remaining < min_rent_lamports {
            return Err(InsufficientFunds.into());
        }

        Self::transfer_lamports(from, to, amount)
    }

    pub fn transfer_lamports(from: AccountInfo, to: AccountInfo, amount: u64) -> Result<()> {
        **from.try_borrow_mut_lamports()? =
            from.lamports().checked_sub(amount).ok_or(ArithmeticError)?;
        **to.try_borrow_mut_lamports()? =
            to.lamports().checked_add(amount).ok_or(ArithmeticError)?;

        Ok(())
    }
}

/// The merkle root and claim tracking data.
#[derive(AnchorSerialize, AnchorDeserialize, Clone, Default, InitSpace)]
pub struct MerkleRoot {
    /// The 256-bit merkle root.
    pub root: [u8; 32],

    /// Maximum number of funds that can ever be claimed from this [MerkleRoot].
    pub max_total_claim: u64,

    /// Maximum number of nodes that can ever be claimed from this [MerkleRoot].
    pub max_num_nodes: u64,

    /// Total funds that have been claimed.
    pub total_funds_claimed: u64,

    /// Number of nodes that have been claimed.
    pub num_nodes_claimed: u64,
}

/// Tracks whether a claimant has already claimed their share.
#[account]
#[derive(Default, InitSpace)]
pub struct ClaimStatus {
    /// The claimant's pubkey.
    pub claimant: Pubkey,

    /// The payer who funded this [ClaimStatus] PDA. Receives the rent refund
    /// when the account is closed via `close_claim_status`.
    pub claim_status_payer: Pubkey,

    /// The amount claimed.
    pub amount: u64,

    /// Epoch (inclusive) until which tips can be claimed.
    /// Copied from TDA which can be closed, but ClaimStatus accounts live longer
    pub expires_at: u64,

    /// The bump used to generate this account.
    pub bump: u8,
}

impl ClaimStatus {
    pub const SEED: &'static [u8] = b"CLAIM_STATUS";
}
