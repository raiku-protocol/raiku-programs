use anchor_lang::{prelude::*, system_program, Discriminator};

declare_id!("4FB6wE3PLQS77we7Xw6gynJyMdMn1W3k1pNyHGXtF6JK");

/// The marketplace service authority - only this keypair can call settle_payment
/// Update this address before deploying to production.
pub const MARKETPLACE_SERVICE_AUTHORITY: Pubkey =
    Pubkey::from_str_const("7KBjjHSk8c92HHckyVH3Hq4bD5UwgB8t8TkoFSZkchjE");

/// Treasury token account for receiving settled payments.
/// Update this address before deploying to production.
pub const TREASURY_ACCOUNTS: [Pubkey; 1] =
    [Pubkey::from_str_const("BMLq2CbpEX8GtuiDVspUFKV3nqgppvpdzCSVu5ie3L5a")];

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

    /// Settles payment by deducting from user's vault and transferring to treasury
    /// Only callable by the marketplace service authority
    pub fn settle_payment(
        ctx: Context<SettlePayment>,
        user_pubkey: Pubkey,
        amount: u64,
    ) -> Result<()> {
        require!(
            ctx.accounts.marketplace_authority.key() == MARKETPLACE_SERVICE_AUTHORITY,
            ErrorCode::UnauthorizedMarketplace
        );
        require!(amount > 0, ErrorCode::ZeroSettlement);

        // Transfer tokens from vault to treasury using PDA signer.
        // We can't make a transfer by calling the system program, because the PDA
        // is owned by this escrow program. So instead we mutate the `lamports` fields.
        // https://stackoverflow.com/a/73609513 I haven't seen anything more idiomatic
        let vault_account_info = ctx.accounts.user_vault.to_account_info();
        let treasury_account_info = ctx.accounts.treasury_account.to_account_info();

        let vault_lamports_initial = vault_account_info.lamports();
        let treasury_lamports_initial = treasury_account_info.lamports();

        **vault_account_info.lamports.borrow_mut() =
            vault_lamports_initial.checked_sub(amount).ok_or(ErrorCode::InsufficientBalance)?;
        **treasury_account_info.lamports.borrow_mut() =
            treasury_lamports_initial.checked_add(amount).ok_or(ErrorCode::Overflow)?;

        msg!("Settled payment of {} SOL from user {} to treasury", amount, user_pubkey);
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
#[instruction(user_pubkey: Pubkey)]
pub struct SettlePayment<'info> {
    /// Marketplace service authority - must match MARKETPLACE_SERVICE_AUTHORITY
    #[account()]
    pub marketplace_authority: Signer<'info>,

    /// User's vault PDA - must exist and have sufficient balance
    #[account(
        mut,
        seeds = [b"user-vault", user_pubkey.as_ref()],
        bump,
        constraint = user_vault.owner == user_pubkey @ ErrorCode::InvalidVaultOwner
    )]
    pub user_vault: Account<'info, UserVault>,

    /// Treasury account - destination of the transfer
    /// Validated against TREASURY_ACCOUNTS[0]
    /// CHECK: The address is checked against a specific whitelist, and is only used to receive
    /// SOL.
    #[account(
        mut,
        address = TREASURY_ACCOUNTS[0],
    )]
    pub treasury_account: AccountInfo<'info>,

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
    #[msg("Unauthorized: only marketplace service can call this instruction")]
    UnauthorizedMarketplace,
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
