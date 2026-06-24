use anchor_lang::{prelude::*, system_program, Discriminator};
use raiku_programs_meta::TIP_ACCOUNTS;
use solana_native_token::LAMPORTS_PER_SOL;

declare_id!("ZXg7U1Jp2SQ4NEdzAW3F678CNjbkeS71GyVj6TesmJY");

/// The minimum amount of SOL that can be deposited.
/// Currently the minimum is 1/100 of a SOL.
pub const MIN_DEPOSIT: u64 = LAMPORTS_PER_SOL / 100;

/// Number of slots into the next epoch that must have elapsed before a closure
/// can be finalized. This gives time for any settlements that were submitted near
/// the epoch boundary to land on-chain before funds are released.
#[cfg(not(feature = "testing"))]
pub const CLOSURE_SETTLEMENT_SLOTS: u64 = 256;
#[cfg(feature = "testing")]
pub const CLOSURE_SETTLEMENT_SLOTS: u64 = 16;

/// Verifies that the given pubkey is one of the 8 valid tip-payment PDAs
fn is_valid_tip_payment_pda(account_key: &Pubkey) -> bool {
    for (pda, _) in TIP_ACCOUNTS.iter() {
        if pda.as_array() == account_key.as_array() {
            return true;
        }
    }
    false
}

#[program]
pub mod escrow_contract {
    use super::*;

    /// Deposits SOL from user to their vault PDA
    pub fn deposit(ctx: Context<Deposit>, amount: u64) -> Result<()> {
        require!(amount >= MIN_DEPOSIT, ErrorCode::DepositBelowMinimum);

        // Transfer SOL from user to vault
        let cpi_context = CpiContext::new(
            *ctx.accounts.system_program.key,
            system_program::Transfer {
                from: ctx.accounts.user.to_account_info(),
                to: ctx.accounts.user_vault.to_account_info(),
            },
        );
        system_program::transfer(cpi_context, amount)?;

        // Update the Vault PDA
        let vault = &mut ctx.accounts.user_vault;
        vault.owner = ctx.accounts.user.key();
        vault.bump = ctx.bumps.user_vault;

        // Cancel any pending closure - depositing signals intent to keep using the account
        if vault.closing_epoch.is_some() {
            vault.closing_epoch = None;
            msg!("Cancelled pending account closure");
        }

        msg!("Deposited {} Lamports to vault", amount);
        Ok(())
    }

    /// Settles payment by transferring SOL from user's vault to a tip-payment PDA
    /// User initiates the transaction - no marketplace authority required
    pub fn settle_payment(
        ctx: Context<SettlePayment>,
        _slot: u64,  // For transaction uniqueness
        _nonce: u64, // For transaction uniqueness
        amount: u64,
    ) -> Result<()> {
        require!(amount > 0, ErrorCode::ZeroSettlement);

        // Verify the destination is a valid tip-payment PDA
        let tip_account_key = ctx.accounts.tip_account.key();
        require!(is_valid_tip_payment_pda(&tip_account_key), ErrorCode::InvalidTipAccount);

        // Transfer lamports from vault to tip account
        // We can't make a transfer by calling the system program, because the PDA
        // is owned by this escrow program. So instead we mutate the `lamports` fields.
        // https://stackoverflow.com/a/73609513 I haven't seen anything more idiomatic
        let vault_account_info = ctx.accounts.user_vault.to_account_info();
        let tip_account_info = ctx.accounts.tip_account.to_account_info();

        let vault_lamports = vault_account_info.lamports();
        let tip_lamports = tip_account_info.lamports();

        **vault_account_info.lamports.borrow_mut() =
            vault_lamports.checked_sub(amount).ok_or(ErrorCode::InsufficientBalance)?;
        **tip_account_info.lamports.borrow_mut() =
            tip_lamports.checked_add(amount).ok_or(ErrorCode::Overflow)?;

        msg!(
            "Settled {} lamports from user {} to tip account {}",
            amount,
            ctx.accounts.user.key(),
            tip_account_key
        );
        Ok(())
    }

    /// Settles payment on behalf of a bidder, authorized by the marketplace
    /// settlement authority instead of the bidder's own signature. This lets the
    /// marketplace pack many settles into one authority-signed transaction (the
    /// bidder is not a tx signer and pays no fee), avoiding the per-bid fee-payer
    /// rent gate and the write-lock contention of a single shared fee payer.
    pub fn settle_payment_authorized(
        ctx: Context<SettlePaymentAuthorized>,
        _slot: u64,  // For transaction uniqueness
        _nonce: u64, // For transaction uniqueness
        amount: u64,
    ) -> Result<()> {
        require!(amount > 0, ErrorCode::ZeroSettlement);

        // Only the configured marketplace settlement authority may settle on
        // behalf of a bidder.
        require_keys_eq!(
            ctx.accounts.authority.key(),
            raiku_programs_meta::SETTLEMENT_AUTHORITY,
            ErrorCode::InvalidSettlementAuthority
        );

        // Verify the destination is a valid tip-payment PDA
        let tip_account_key = ctx.accounts.tip_account.key();
        require!(is_valid_tip_payment_pda(&tip_account_key), ErrorCode::InvalidTipAccount);

        // Transfer lamports from vault to tip account (see settle_payment for why
        // we mutate `lamports` directly rather than via the system program).
        let vault_account_info = ctx.accounts.user_vault.to_account_info();
        let tip_account_info = ctx.accounts.tip_account.to_account_info();

        let vault_lamports = vault_account_info.lamports();
        let tip_lamports = tip_account_info.lamports();

        **vault_account_info.lamports.borrow_mut() =
            vault_lamports.checked_sub(amount).ok_or(ErrorCode::InsufficientBalance)?;
        **tip_account_info.lamports.borrow_mut() =
            tip_lamports.checked_add(amount).ok_or(ErrorCode::Overflow)?;

        msg!(
            "Authority settled {} lamports from user {} to tip account {}",
            amount,
            ctx.accounts.user.key(),
            tip_account_key
        );
        Ok(())
    }

    /// Allows a user to initiate closure of their vault.
    /// Making this request is the first part of a two part process.
    /// The closure can only be finalized in the following epoch (plus a
    /// settlement margin), to ensure all pending auctions can settle.
    pub fn initiate_closure(ctx: Context<InitiateClosure>) -> Result<()> {
        // Check whether closure is already pending
        let vault = &mut ctx.accounts.user_vault;
        require!(vault.closing_epoch.is_none(), ErrorCode::AlreadyClosing);

        // Record the current epoch so we can enforce the epoch-based delay
        let current_epoch =
            Clock::get().expect("Should be able to get the clock from onchain").epoch;

        // Update the Vault PDA to mark the closure request
        vault.closing_epoch = Some(current_epoch);

        msg!(
            "Closure initiated in epoch {current_epoch}; eligible from epoch {}",
            current_epoch + 1
        );
        Ok(())
    }

    /// Completes the closure of an account that has previously initiated
    /// closure. The closure is only allowed in the epoch following the one
    /// in which it was initiated, plus a margin of CLOSURE_SETTLEMENT_SLOTS
    /// slots from the start of that epoch to allow pending settlements to clear.
    pub fn finalize_closure(ctx: Context<FinalizeClosure>) -> Result<()> {
        let vault = &ctx.accounts.user_vault;
        let clock = Clock::get().expect("Should be able to get the clock from onchain");

        // Make sure closure was requested
        let Some(closing_epoch) = vault.closing_epoch else {
            return Err(ErrorCode::ClosingNotInitiated.into());
        };

        // Must be in a strictly later epoch
        require!(clock.epoch > closing_epoch, ErrorCode::UnripeForClosing);

        // Within that later epoch, enforce a slot margin so that any settlements
        // that were submitted near the epoch boundary have time to land.
        let epoch_schedule = EpochSchedule::get().expect("Should be able to get epoch schedule");
        let epoch_start_slot = epoch_schedule.get_first_slot_in_epoch(clock.epoch);
        let slots_into_epoch = clock.slot.saturating_sub(epoch_start_slot);
        require!(slots_into_epoch >= CLOSURE_SETTLEMENT_SLOTS, ErrorCode::UnripeForClosing);

        msg!("Account closed");
        Ok(())
    }
}

#[derive(Accounts)]
pub struct Deposit<'info> {
    #[account(mut)]
    pub user: Signer<'info>,

    /// User's vault PDA - stores deposit state
    #[account(
        init_if_needed,
        payer = user,
        space = UserVault::DISCRIMINATOR.len() + UserVault::INIT_SPACE,
        seeds = [b"user-vault", user.key().as_ref()],
        bump
    )]
    pub user_vault: Account<'info, UserVault>,

    /// The Solana System Program - Invoked by `init_if_needed` to create new accounts
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct SettlePayment<'info> {
    /// User who owns the vault and initiates the settlement
    pub user: Signer<'info>,

    /// User's vault PDA - derived from the user signer
    #[account(
        mut,
        seeds = [b"user-vault", user.key().as_ref()],
        bump = user_vault.bump,
        constraint = user_vault.owner == user.key() @ ErrorCode::InvalidVaultOwner
    )]
    pub user_vault: Account<'info, UserVault>,

    /// Tip payment account - must be one of the 8 valid tip-payment PDAs
    /// CHECK: Verified against derived tip-payment PDAs in instruction logic
    #[account(mut)]
    pub tip_account: UncheckedAccount<'info>,
}

#[derive(Accounts)]
pub struct SettlePaymentAuthorized<'info> {
    /// Marketplace settlement authority. Signs (and typically pays the fee for)
    /// the settlement on the bidder's behalf. Checked against
    /// `raiku_programs_meta::SETTLEMENT_AUTHORITY` in the handler.
    pub authority: Signer<'info>,

    /// CHECK: vault-owner reference only; constrained to equal `user_vault.owner`
    /// and used to derive the vault PDA below. Never written or signed.
    pub user: UncheckedAccount<'info>,

    /// User's vault PDA - derived from the (non-signing) `user` account
    #[account(
        mut,
        seeds = [b"user-vault", user.key().as_ref()],
        bump = user_vault.bump,
        constraint = user_vault.owner == user.key() @ ErrorCode::InvalidVaultOwner
    )]
    pub user_vault: Account<'info, UserVault>,

    /// Tip payment account - must be one of the 8 valid tip-payment PDAs
    /// CHECK: Verified against derived tip-payment PDAs in instruction logic
    #[account(mut)]
    pub tip_account: UncheckedAccount<'info>,
}

#[derive(Accounts)]
pub struct InitiateClosure<'info> {
    /// The user who wishes to close their account
    #[account()]
    pub user: Signer<'info>,

    /// User's vault PDA - must exist and have sufficient balance
    #[account(
        mut,
        seeds = [b"user-vault", user.key().as_ref()],
        bump = user_vault.bump,
        constraint = user_vault.owner == user.key() @ ErrorCode::InvalidVaultOwner
    )]
    pub user_vault: Account<'info, UserVault>,
}

#[derive(Accounts)]
pub struct FinalizeClosure<'info> {
    /// The user who wishes to close their account
    #[account(mut)]
    pub user: Signer<'info>,

    /// User's existing vault PDA - must exist and have sufficient balance
    #[account(
        mut,
        close = user,
        seeds = [b"user-vault", user.key().as_ref()],
        bump = user_vault.bump,
        constraint = user_vault.owner == user.key() @ ErrorCode::InvalidVaultOwner
    )]
    pub user_vault: Account<'info, UserVault>,
}

/// Per-user vault account that tracks deposited SOL
/// We store the owner account for simple indexing off-chain.
#[account]
#[derive(InitSpace)]
pub struct UserVault {
    /// Owner of this vault
    pub owner: Pubkey,

    /// Whether an account is in the process of being closed.
    /// Normal active accounts will store `None`.
    ///
    /// Accounts that have initiated closure store the epoch number in which
    /// the closure was requested. The closure can only be finalized in a
    /// later epoch, with a slot margin to allow pending settlements to complete.
    pub closing_epoch: Option<u64>,

    /// Canonical PDA bump for `[b"user-vault", owner]`. Storing it lets settle/closure
    /// instructions skip `find_program_address` and stay within the 10K CU limit on
    /// settlement transactions.
    pub bump: u8,
}

#[error_code]
pub enum ErrorCode {
    #[msg("Deposit amount must be greater than the minimum")]
    DepositBelowMinimum,
    #[msg("Arithmetic overflow")]
    Overflow,
    #[msg("Invalid tip account: destination must be a valid tip-payment PDA")]
    InvalidTipAccount,
    #[msg("Insufficient balance in vault")]
    InsufficientBalance,
    #[msg("Vault owner does not match expected user")]
    InvalidVaultOwner,
    #[msg("Settling payments of zero value is not allowed")]
    ZeroSettlement,
    #[msg("Cannot initiate closure because account is already closing")]
    AlreadyClosing,
    #[msg("You must initiate closure before you can finalize it")]
    ClosingNotInitiated,
    #[msg("Closing is initiated, but the waiting period has not yet elapsed")]
    UnripeForClosing,
    #[msg("Signer is not the configured marketplace settlement authority")]
    InvalidSettlementAuthority,
}
