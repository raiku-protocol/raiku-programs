use anchor_lang::{prelude::*, system_program, Discriminator};

declare_id!("FMAiZQbHWMKtXQfvYfMzswQH5AmBggPFXYhSFnZTSqUS");

/// The marketplace service authority - only this keypair can call settle_payment
/// Update this address before deploying to production.
pub const MARKETPLACE_SERVICE_AUTHORITY: Pubkey =
    Pubkey::from_str_const("7KBjjHSk8c92HHckyVH3Hq4bD5UwgB8t8TkoFSZkchjE");

/// Treasury token account for receiving settled payments.
/// Update this address before deploying to production.
pub const TREASURY_ACCOUNTS: [Pubkey; 1] = [
    Pubkey::from_str_const("BMLq2CbpEX8GtuiDVspUFKV3nqgppvpdzCSVu5ie3L5a"),
];

/// The number of lamports in a single SOL.
/// This constant exists in `spl-tokens` but not in anchor_lang, so just define it.
pub const LAMPORTS_PER_SOL: u64 = 1_000_000_000;

/// The minimum amount of SOL that can be deposited.
/// Currently the minimum is 1/100 of a SOL.
pub const MIN_DEPOSIT: u64 = LAMPORTS_PER_SOL / 100;

#[program]
pub mod escrow_contract {
    use super::*;

    /// Deposits RAIKU tokens from user to their vault PDA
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
        // TODO is it necessary to have any storage in the PDA at all?
        // We can already tell whether the user is the correct owner based on the seed.
        // Only reason I can see to keep it is to have a backwards mapping from PDAs to owners.
        let vault = &mut ctx.accounts.user_vault;
        vault.owner = ctx.accounts.user.key();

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

        **vault_account_info.lamports.borrow_mut() = vault_lamports_initial.checked_sub(amount).ok_or(ErrorCode::InsufficientBalance)?;
        **treasury_account_info.lamports.borrow_mut() = treasury_lamports_initial.checked_add(amount).ok_or(ErrorCode::Overflow)?;

        msg!("Settled payment of {} RAIKU tokens from user {} to treasury", amount, user_pubkey);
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
    #[account(mut)]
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
    /// CHECK: The address is checked against a specific whitelist, and is only used to receive SOL.
    /// TODO (Is the above check comment correct?)
    #[account(
        mut,
        address = TREASURY_ACCOUNTS[0],
    )]
    pub treasury_account: AccountInfo<'info>,

    /// The Solana System Program
    pub system_program: Program<'info, System>,
}

/// Per-user vault account that tracks deposited tokens
#[account]
#[derive(InitSpace)]
pub struct UserVault {
    /// Owner of this vault
    pub owner: Pubkey,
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
}
