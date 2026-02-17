use anchor_lang::{prelude::*, system_program, Discriminator};

declare_id!("4FB6wE3PLQS77we7Xw6gynJyMdMn1W3k1pNyHGXtF6JK");

/// Tip Payment Program ID - used to verify destination accounts are valid tip PDAs
pub const TIP_PAYMENT_PROGRAM_ID: Pubkey =
    Pubkey::from_str_const("3FUZ2qcHUebKbRCJCaYEHffYBbXjL8tJxHx36GcihXcw");

/// Seeds for the 8 tip payment account PDAs
pub const TIP_ACCOUNT_SEEDS: [&[u8]; 8] = [
    b"TIP_ACCOUNT_0",
    b"TIP_ACCOUNT_1",
    b"TIP_ACCOUNT_2",
    b"TIP_ACCOUNT_3",
    b"TIP_ACCOUNT_4",
    b"TIP_ACCOUNT_5",
    b"TIP_ACCOUNT_6",
    b"TIP_ACCOUNT_7",
];

/// The number of lamports in a single SOL.
/// This constant exists in `spl-tokens` but not in anchor_lang, so just define it.
pub const LAMPORTS_PER_SOL: u64 = 1_000_000_000;

/// The minimum amount of SOL that can be deposited.
/// Currently the minimum is 1/100 of a SOL.
pub const MIN_DEPOSIT: u64 = LAMPORTS_PER_SOL / 100;

/// The minimum amount of time (specified in slots) that a user must wait before closing their
/// account. While the account is closing, settlements may occur, but no new deposits or bids may be
/// placed.
// TODO: currently it's hardcoded to private devnet values
// (i.e.: `marketplace.auction_hub.total_auction_duration` +
// `marketplace.auction_hub.lookahead_slots`) https://github.com/raiku-protocol/ackermann/blob/c6621fd1cf7ae5854af0a935c64747a5cc2e30cd/crates/marketplace/etc/default.toml#L103
const AUCTION_DURATION: u64 = 100;
const LOOKAHEAD_SLOTS: u64 = 150;
/// Buffer for off-chain service to detect closure via Geyser and stop accepting bids
const CLOSURE_DETECTION_BUFFER: u64 = 50;
pub const WITHDRAWAL_COOLDOWN_PERIOD: u64 =
    AUCTION_DURATION + LOOKAHEAD_SLOTS + CLOSURE_DETECTION_BUFFER;

/// Verifies that the given pubkey is one of the 8 valid tip-payment PDAs
fn is_valid_tip_payment_pda(account_key: &Pubkey) -> bool {
    for seed in TIP_ACCOUNT_SEEDS.iter() {
        let (derived_pda, _bump) = Pubkey::find_program_address(&[*seed], &TIP_PAYMENT_PROGRAM_ID);
        if derived_pda == *account_key {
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
        require!(amount > MIN_DEPOSIT, ErrorCode::DepositBelowMinimum);

        // Transfer SOL from user to vault
        let cpi_context = CpiContext::new(
            ctx.accounts.system_program.to_account_info(),
            system_program::Transfer {
                from: ctx.accounts.user.to_account_info(),
                to: ctx.accounts.user_vault.to_account_info(),
            },
        );
        system_program::transfer(cpi_context, amount)?;

        // Update the Vault PDA
        let vault = &mut ctx.accounts.user_vault;
        vault.owner = ctx.accounts.user.key();

        // Cancel any pending closure - depositing signals intent to keep using the account
        if vault.closing_at.is_some() {
            vault.closing_at = None;
            msg!("Cancelled pending account closure");
        }

        msg!("Deposited {} SOL to vault", amount);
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

    /// Allows a user to request account closure in the future.
    /// Making this request is the first part of a two part process.
    /// After the waiting period elapses, the user may complete the closure
    /// thereby withdrawing their remaining deposit amount.
    pub fn initiate_closure(ctx: Context<InitiateClosure>) -> Result<()> {
        // Check whether account is already closing
        let vault = &mut ctx.accounts.user_vault;
        require!(vault.closing_at.is_none(), ErrorCode::AlreadyClosing);

        // Calculate the closing slot based on the current slot
        let closing_at = Clock::get().expect("Should be able to get the clock from onchain").slot +
            WITHDRAWAL_COOLDOWN_PERIOD;

        // Update the Vault PDA to mark the account as closing
        vault.closing_at = Some(closing_at);

        msg!("Marked account for closure at {closing_at}");
        Ok(())
    }

    /// Completes the closure of an account that has previously initiated
    /// closure passed the waiting period. Upon successful closure, all
    /// funds in the vault are returned to the user and the vault PDA reaped.
    pub fn finalize_closure(ctx: Context<FinalizeClosure>) -> Result<()> {
        let vault = &mut ctx.accounts.user_vault;
        let current_slot = Clock::get().expect("Should be able to get the clock from onchain").slot;

        // Make sure the account is eligible for closing
        let Some(closing_at) = vault.closing_at else {
            return Err(ErrorCode::ClosingNotInitiated.into());
        };
        require!(current_slot >= closing_at, ErrorCode::UnripeForClosing);

        // Get account info for lamport manipulation
        let vault_account_info = vault.to_account_info();
        let user_account_info = ctx.accounts.user.to_account_info();

        // Transfer all lamports (deposits + rent exemption) from vault to user.
        // When lamports reach 0, Solana runtime garbage collects the account.
        let vault_lamports = vault_account_info.lamports();

        **vault_account_info.lamports.borrow_mut() = 0;
        **user_account_info.lamports.borrow_mut() =
            user_account_info.lamports().checked_add(vault_lamports).ok_or(ErrorCode::Overflow)?;

        msg!("Account closed, returned {} lamports to user", vault_lamports);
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
        bump,
        constraint = user_vault.owner == user.key() @ ErrorCode::InvalidVaultOwner
    )]
    pub user_vault: Account<'info, UserVault>,

    /// Tip payment account - must be one of the 8 valid tip-payment PDAs
    /// CHECK: Verified against derived tip-payment PDAs in instruction logic
    #[account(mut)]
    pub tip_account: AccountInfo<'info>,

    /// The Solana System Program
    pub system_program: Program<'info, System>,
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
        bump,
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
        seeds = [b"user-vault", user.key().as_ref()],
        bump,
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
    /// Accounts that are being closed store a block (or slot?) number at which
    /// the closure can be completed and deposit refund issued.
    pub closing_at: Option<u64>,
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
}
