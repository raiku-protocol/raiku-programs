use anchor_lang::prelude::*;

pub mod merkle_proof;
pub mod state;
pub mod vote_state;

pub use state::{ClaimStatus, Config, MerkleRoot, TipDistributionAccount};

declare_id!("ACtcK99427U2aqQN8LqJx286fHoTX3kTM6VxFogw2qew");

#[program]
pub mod tip_distribution {
    use super::*;
    use crate::vote_state::VoteState;

    /// Initialize a singleton instance of the [Config] account.
    pub fn initialize(
        ctx: Context<Initialize>,
        authority: Pubkey,
        expired_funds_account: Pubkey,
        num_epochs_valid: u64,
        max_validator_commission_bps: u16,
    ) -> Result<()> {
        let cfg = &mut ctx.accounts.config;
        cfg.authority = authority;
        cfg.expired_funds_account = expired_funds_account;
        cfg.num_epochs_valid = num_epochs_valid;
        cfg.max_validator_commission_bps = max_validator_commission_bps;
        cfg.validate()?;

        Ok(())
    }

    /// Update config fields. Only the [Config] authority can invoke this.
    pub fn update_config(ctx: Context<UpdateConfig>, new_config: Config) -> Result<()> {
        UpdateConfig::auth(&ctx)?;

        let config = &mut ctx.accounts.config;
        config.authority = new_config.authority;
        config.expired_funds_account = new_config.expired_funds_account;
        config.num_epochs_valid = new_config.num_epochs_valid;
        config.max_validator_commission_bps = new_config.max_validator_commission_bps;
        config.validate()?;

        emit!(ConfigUpdatedEvent { authority: ctx.accounts.authority.key() });

        Ok(())
    }

    /// Initialize a new [TipDistributionAccount] associated with the given validator vote key
    /// and current epoch.
    pub fn initialize_tip_distribution_account(
        ctx: Context<InitializeTipDistributionAccount>,
        merkle_root_upload_authority: Pubkey,
        validator_commission_bps: u16,
        epoch: u64,
    ) -> Result<()> {
        if validator_commission_bps > ctx.accounts.config.max_validator_commission_bps {
            return Err(ErrorCode::MaxValidatorCommissionFeeBpsExceeded.into());
        }

        let validator_vote_account_node_pubkey =
            VoteState::deserialize_node_pubkey(&ctx.accounts.validator_vote_account)?;
        if validator_vote_account_node_pubkey != *ctx.accounts.signer.key {
            return Err(ErrorCode::Unauthorized.into());
        }

        let current_epoch = Clock::get()?.epoch;
        require!(epoch == current_epoch, ErrorCode::InvalidEpoch);

        let tda = &mut ctx.accounts.tip_distribution_account;
        tda.validator_vote_account = ctx.accounts.validator_vote_account.key();
        tda.epoch_created_at = current_epoch;
        tda.validator_commission_bps = validator_commission_bps;
        tda.merkle_root_upload_authority = merkle_root_upload_authority;
        tda.merkle_root = None;
        tda.expires_at = current_epoch
            .checked_add(ctx.accounts.config.num_epochs_valid)
            .ok_or(ErrorCode::ArithmeticError)?;
        tda.bump = ctx.bumps.tip_distribution_account;
        tda.validate()?;

        emit!(TipDistributionAccountInitializedEvent { tip_distribution_account: tda.key() });

        Ok(())
    }

    /// Upload a merkle root for the given [TipDistributionAccount].
    /// Only the merkle_root_upload_authority can invoke this.
    pub fn upload_merkle_root(
        ctx: Context<UploadMerkleRoot>,
        root: [u8; 32],
        max_total_claim: u64,
        max_num_nodes: u64,
        _epoch: u64,
    ) -> Result<()> {
        UploadMerkleRoot::auth(&ctx)?;

        let tda = &mut ctx.accounts.tip_distribution_account;

        // Cannot upload if already expired
        if Clock::get()?.epoch > tda.expires_at {
            return Err(ErrorCode::ExpiredTipDistributionAccount.into());
        }

        // Cannot upload if merkle root already exists
        if tda.merkle_root.is_some() {
            return Err(ErrorCode::MerkleRootAlreadyUploaded.into());
        }

        tda.merkle_root = Some(MerkleRoot {
            root,
            max_total_claim,
            max_num_nodes,
            total_funds_claimed: 0,
            num_nodes_claimed: 0,
        });

        emit!(MerkleRootUploadedEvent {
            tip_distribution_account: tda.key(),
            root,
            max_total_claim,
            max_num_nodes,
        });

        Ok(())
    }

    /// Anyone can invoke this only after the [TipDistributionAccount] has expired.
    /// This instruction will send any unclaimed funds to the designated `expired_funds_account`
    /// before closing and returning the rent exempt funds to the validator.
    pub fn close_tip_distribution_account(
        ctx: Context<CloseTipDistributionAccount>,
        _epoch: u64,
    ) -> Result<()> {
        CloseTipDistributionAccount::auth(&ctx)?;

        let tda = &mut ctx.accounts.tip_distribution_account;

        if Clock::get()?.epoch <= tda.expires_at {
            return Err(ErrorCode::PrematureCloseTipDistributionAccount.into());
        }

        let expired_amount = TipDistributionAccount::claim_expired(
            tda.to_account_info(),
            ctx.accounts.expired_funds_account.to_account_info(),
        )?;
        tda.validate()?;

        emit!(TipDistributionAccountClosedEvent {
            expired_funds_account: ctx.accounts.expired_funds_account.key(),
            tip_distribution_account: tda.key(),
            expired_amount,
        });

        Ok(())
    }

    /// Claim tips from a [TipDistributionAccount] using a merkle proof.
    pub fn claim(ctx: Context<Claim>, epoch: u64, amount: u64, proof: Vec<[u8; 32]>) -> Result<()> {
        let tda = &mut ctx.accounts.tip_distribution_account;

        // Cannot claim if expired
        if Clock::get()?.epoch > tda.expires_at {
            return Err(ErrorCode::ExpiredTipDistributionAccount.into());
        }

        // Merkle root must exist
        let merkle_root = tda.merkle_root.as_mut().ok_or(ErrorCode::MerkleRootNotUploaded)?;

        // Verify the merkle proof
        let claimant = ctx.accounts.claimant.key();
        let leaf =
            solana_keccak_hasher::hashv(&[&claimant.to_bytes(), &amount.to_le_bytes()]).to_bytes();

        if !merkle_proof::verify(proof, merkle_root.root, leaf) {
            return Err(ErrorCode::InvalidProof.into());
        }

        // Update claim tracking
        merkle_root.total_funds_claimed = merkle_root
            .total_funds_claimed
            .checked_add(amount)
            .ok_or(ErrorCode::ArithmeticError)?;
        if merkle_root.total_funds_claimed > merkle_root.max_total_claim {
            return Err(ErrorCode::ExceedsMaxClaim.into());
        }

        merkle_root.num_nodes_claimed =
            merkle_root.num_nodes_claimed.checked_add(1).ok_or(ErrorCode::ArithmeticError)?;
        if merkle_root.num_nodes_claimed > merkle_root.max_num_nodes {
            return Err(ErrorCode::ExceedsMaxNumNodes.into());
        }

        // Initialize claim status
        let claim_status = &mut ctx.accounts.claim_status;
        claim_status.claimant = claimant;
        claim_status.claim_status_payer = ctx.accounts.payer.key();
        claim_status.tip_distribution_account = tda.key();
        claim_status.amount = amount;
        claim_status.bump = ctx.bumps.claim_status;

        // Transfer lamports from TDA to claimant
        TipDistributionAccount::transfer_lamports(
            tda.to_account_info(),
            ctx.accounts.claimant.to_account_info(),
            amount,
        )?;

        emit!(ClaimEvent { tip_distribution_account: tda.key(), claimant, amount, epoch });

        Ok(())
    }

    /// Close a [ClaimStatus] account and return rent to the original payer
    /// that funded the PDA during `claim`. Can only be called after the TDA
    /// has expired.
    pub fn close_claim_status(ctx: Context<CloseClaimStatus>, _epoch: u64) -> Result<()> {
        let tda = &ctx.accounts.tip_distribution_account;

        // Can only close after TDA has expired
        if Clock::get()?.epoch <= tda.expires_at {
            return Err(ErrorCode::PrematureCloseClaimStatus.into());
        }

        emit!(ClaimStatusClosedEvent {
            claim_status: ctx.accounts.claim_status.key(),
            claim_status_payer: ctx.accounts.claim_status_payer.key(),
        });

        Ok(())
    }
}

#[error_code]
pub enum ErrorCode {
    #[msg("Account failed validation.")]
    AccountValidationFailure,

    #[msg("Encountered an arithmetic under/overflow error.")]
    ArithmeticError,

    #[msg("Supplied epoch does not match current epoch.")]
    InvalidEpoch,

    #[msg("Validator's commission basis points must be less than or equal to the Config account's max_validator_commission_bps.")]
    MaxValidatorCommissionFeeBpsExceeded,

    #[msg("The given TipDistributionAccount is not ready to be closed.")]
    PrematureCloseTipDistributionAccount,

    #[msg("Unauthorized signer.")]
    Unauthorized,

    #[msg("The tip distribution account has expired.")]
    ExpiredTipDistributionAccount,

    #[msg("The maximum number of funds to be claimed has been exceeded.")]
    ExceedsMaxClaim,

    #[msg("The maximum number of claims has been exceeded.")]
    ExceedsMaxNumNodes,

    #[msg("A merkle root has already been uploaded for this account.")]
    MerkleRootAlreadyUploaded,

    #[msg("No merkle root has been uploaded for this account.")]
    MerkleRootNotUploaded,

    #[msg("Invalid merkle proof.")]
    InvalidProof,

    #[msg("The claim status account is not ready to be closed.")]
    PrematureCloseClaimStatus,
}

// ============================================================================
// Account Validation Structs
// ============================================================================

#[derive(Accounts)]
pub struct Initialize<'info> {
    #[account(
        init,
        seeds = [Config::SEED],
        bump,
        payer = initializer,
        space = Config::DISCRIMINATOR.len() + Config::INIT_SPACE,
        rent_exempt = enforce
    )]
    pub config: Account<'info, Config>,

    pub system_program: Program<'info, System>,

    #[account(mut)]
    pub initializer: Signer<'info>,
}

#[derive(Accounts)]
pub struct UpdateConfig<'info> {
    #[account(mut, seeds = [Config::SEED], bump, rent_exempt = enforce)]
    pub config: Account<'info, Config>,

    #[account(mut)]
    pub authority: Signer<'info>,
}

impl UpdateConfig<'_> {
    fn auth(ctx: &Context<UpdateConfig>) -> Result<()> {
        if ctx.accounts.config.authority != ctx.accounts.authority.key() {
            Err(ErrorCode::Unauthorized.into())
        } else {
            Ok(())
        }
    }
}

#[derive(Accounts)]
#[instruction(
    _merkle_root_upload_authority: Pubkey,
    _validator_commission_bps: u16,
    epoch: u64
)]
pub struct InitializeTipDistributionAccount<'info> {
    #[account(seeds = [Config::SEED], bump, rent_exempt = enforce)]
    pub config: Account<'info, Config>,

    #[account(
        init,
        seeds = [
            TipDistributionAccount::SEED,
            validator_vote_account.key().as_ref(),
            epoch.to_le_bytes().as_ref(),
        ],
        bump,
        payer = signer,
        space = TipDistributionAccount::DISCRIMINATOR.len() + TipDistributionAccount::INIT_SPACE,
        rent_exempt = enforce
    )]
    pub tip_distribution_account: Account<'info, TipDistributionAccount>,

    /// CHECK: Safe because we check the vote program is the owner before deserialization.
    /// The validator's vote account is used to check this transaction's signer is also the
    /// validator identity.
    pub validator_vote_account: UncheckedAccount<'info>,

    /// Must be equal to the supplied validator vote account's node pubkey (validator identity).
    #[account(mut)]
    pub signer: Signer<'info>,

    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
#[instruction(_root: [u8; 32], _max_total_claim: u64, _max_num_nodes: u64, epoch: u64)]
pub struct UploadMerkleRoot<'info> {
    #[account(
        mut,
        seeds = [
            TipDistributionAccount::SEED,
            validator_vote_account.key().as_ref(),
            epoch.to_le_bytes().as_ref(),
        ],
        bump = tip_distribution_account.bump,
    )]
    pub tip_distribution_account: Account<'info, TipDistributionAccount>,

    /// CHECK: Used only for PDA derivation.
    pub validator_vote_account: UncheckedAccount<'info>,

    /// The merkle root upload authority for this TDA.
    pub signer: Signer<'info>,
}

impl UploadMerkleRoot<'_> {
    fn auth(ctx: &Context<UploadMerkleRoot>) -> Result<()> {
        if ctx.accounts.tip_distribution_account.merkle_root_upload_authority !=
            ctx.accounts.signer.key()
        {
            Err(ErrorCode::Unauthorized.into())
        } else {
            Ok(())
        }
    }
}

#[derive(Accounts)]
#[instruction(epoch: u64)]
pub struct CloseTipDistributionAccount<'info> {
    #[account(seeds = [Config::SEED], bump, rent_exempt = enforce)]
    pub config: Account<'info, Config>,

    /// CHECK: safe see auth fn
    #[account(mut)]
    pub expired_funds_account: UncheckedAccount<'info>,

    #[account(
        mut,
        close = validator_vote_account,
        seeds = [
            TipDistributionAccount::SEED,
            validator_vote_account.key().as_ref(),
            epoch.to_le_bytes().as_ref(),
        ],
        bump = tip_distribution_account.bump,
    )]
    pub tip_distribution_account: Account<'info, TipDistributionAccount>,

    /// CHECK: safe see auth fn
    #[account(mut)]
    pub validator_vote_account: UncheckedAccount<'info>,

    /// Anyone can crank this instruction.
    #[account(mut)]
    pub signer: Signer<'info>,
}

impl CloseTipDistributionAccount<'_> {
    fn auth(ctx: &Context<CloseTipDistributionAccount>) -> Result<()> {
        if ctx.accounts.config.expired_funds_account != ctx.accounts.expired_funds_account.key() {
            Err(ErrorCode::Unauthorized.into())
        } else {
            Ok(())
        }
    }
}

#[derive(Accounts)]
#[instruction(epoch: u64)]
pub struct Claim<'info> {
    #[account(
        mut,
        seeds = [
            TipDistributionAccount::SEED,
            tip_distribution_account.validator_vote_account.as_ref(),
            epoch.to_le_bytes().as_ref(),
        ],
        bump,
    )]
    pub tip_distribution_account: Account<'info, TipDistributionAccount>,

    #[account(
        init,
        seeds = [
            ClaimStatus::SEED,
            claimant.key().as_ref(),
            tip_distribution_account.key().as_ref(),
        ],
        bump,
        payer = payer,
        space = ClaimStatus::DISCRIMINATOR.len() + ClaimStatus::INIT_SPACE,
        rent_exempt = enforce
    )]
    pub claim_status: Account<'info, ClaimStatus>,

    /// The account claiming tips.
    /// CHECK: Can be any account - tips can be claimed to any address.
    #[account(mut)]
    pub claimant: UncheckedAccount<'info>,

    /// The account paying for the claim status PDA rent.
    #[account(mut)]
    pub payer: Signer<'info>,

    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
#[instruction(epoch: u64)]
pub struct CloseClaimStatus<'info> {
    #[account(
        seeds = [
            TipDistributionAccount::SEED,
            tip_distribution_account.validator_vote_account.as_ref(),
            epoch.to_le_bytes().as_ref(),
        ],
        bump = tip_distribution_account.bump,
    )]
    pub tip_distribution_account: Account<'info, TipDistributionAccount>,

    #[account(
        mut,
        close = claim_status_payer,
        seeds = [
            ClaimStatus::SEED,
            claim_status.claimant.as_ref(),
            tip_distribution_account.key().as_ref(),
        ],
        bump = claim_status.bump,
    )]
    pub claim_status: Account<'info, ClaimStatus>,

    /// CHECK: The original payer receives rent back.
    #[account(mut, address = claim_status.claim_status_payer)]
    pub claim_status_payer: UncheckedAccount<'info>,

    /// Anyone can crank this instruction.
    pub signer: Signer<'info>,
}

// ============================================================================
// Events
// ============================================================================

#[event]
pub struct ConfigUpdatedEvent {
    /// Who updated it.
    pub authority: Pubkey,
}

#[event]
pub struct TipDistributionAccountInitializedEvent {
    pub tip_distribution_account: Pubkey,
}

#[event]
pub struct MerkleRootUploadedEvent {
    pub tip_distribution_account: Pubkey,
    pub root: [u8; 32],
    pub max_total_claim: u64,
    pub max_num_nodes: u64,
}

#[event]
pub struct TipDistributionAccountClosedEvent {
    /// Account where unclaimed funds were transferred to.
    pub expired_funds_account: Pubkey,

    /// [TipDistributionAccount] closed.
    pub tip_distribution_account: Pubkey,

    /// Unclaimed amount transferred.
    pub expired_amount: u64,
}

#[event]
pub struct ClaimEvent {
    pub tip_distribution_account: Pubkey,
    pub claimant: Pubkey,
    pub amount: u64,
    pub epoch: u64,
}

#[event]
pub struct ClaimStatusClosedEvent {
    /// [ClaimStatus] account that was closed.
    pub claim_status: Pubkey,

    /// Account that received the rent refund.
    pub claim_status_payer: Pubkey,
}
