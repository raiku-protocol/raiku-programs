use anchor_lang::{prelude::*, Discriminator};
use anchor_spl::{
    associated_token::{AssociatedToken, spl_associated_token_account::solana_program::native_token::LAMPORTS_PER_SOL},
    token::{self, Mint, Token, TokenAccount, Transfer},
};

declare_id!("FMAiZQbHWMKtXQfvYfMzswQH5AmBggPFXYhSFnZTSqUS");

/// The authorized RAIKU token mint address
/// This is compiled into the program and cannot be changed after deployment.
/// Update this address before deploying to production.
pub const RAIKU_MINT: Pubkey =
    Pubkey::from_str_const("4HRHyxfA44mNwzAkcqpGjcnibLe9HDnaGCcxuh7TL1Xx");

/// The marketplace service authority - only this keypair can call settle_payment
/// Update this address before deploying to production.
pub const MARKETPLACE_SERVICE_AUTHORITY: Pubkey =
    Pubkey::from_str_const("7KBjjHSk8c92HHckyVH3Hq4bD5UwgB8t8TkoFSZkchjE");

/// Treasury token account for receiving settled payments
/// This is a RAIKU token account. Update this address before deploying to production.
pub const TREASURY_ACCOUNTS: [Pubkey; 1] = [
    // Corresponds to: BMLq2CbpEX8GtuiDVspUFKV3nqgppvpdzCSVu5ie3L5a
    Pubkey::from_str_const("2B2fgqbosRmRh5Jfee1CcguK748eHpMAATiJvBvT2xDa"),
];

/// The minimum amount of SOL that can be deposited.
/// Currently the minimum is 1/100 of a SOL.
pub const MIN_DEPOSIT: u64 = LAMPORTS_PER_SOL / 100;

#[program]
pub mod escrow_contract {
    use super::*;

    /// Deposits RAIKU tokens from user to their vault PDA
    pub fn deposit(ctx: Context<Deposit>, amount: u64) -> Result<()> {
        require!(amount > MIN_DEPOSIT, ErrorCode::DepositBelowMinimum);

        // Transfer tokens from user to vault
        let cpi_accounts = Transfer {
            from: ctx.accounts.user_token_account.to_account_info(),
            to: ctx.accounts.vault_token_account.to_account_info(),
            authority: ctx.accounts.user.to_account_info(),
        };

        let cpi_program = ctx.accounts.token_program.to_account_info();
        let cpi_ctx = CpiContext::new(cpi_program, cpi_accounts);

        token::transfer(cpi_ctx, amount)?;

        let vault = &mut ctx.accounts.user_vault;
        vault.owner = ctx.accounts.user.key();
        vault.deposited_amount =
            vault.deposited_amount.checked_add(amount).ok_or(ErrorCode::Overflow)?;

        msg!("Deposited {} RAIKU tokens to vault", amount);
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

        let vault = &mut ctx.accounts.user_vault;
        vault.deposited_amount =
            vault.deposited_amount.checked_sub(amount).ok_or(ErrorCode::InsufficientBalance)?;

        // Transfer tokens from vault to treasury using PDA signer
        let seeds = &[b"user-vault", user_pubkey.as_ref(), &[ctx.bumps.user_vault]];
        let signer_seeds = &[&seeds[..]];

        let cpi_accounts = Transfer {
            from: ctx.accounts.vault_token_account.to_account_info(),
            to: ctx.accounts.treasury_token_account.to_account_info(),
            authority: ctx.accounts.user_vault.to_account_info(),
        };

        let cpi_program = ctx.accounts.token_program.to_account_info();
        let cpi_ctx = CpiContext::new_with_signer(cpi_program, cpi_accounts, signer_seeds);

        token::transfer(cpi_ctx, amount)?;

        msg!("Settled payment of {} RAIKU tokens from user {} to treasury", amount, user_pubkey);
        Ok(())
    }
}

#[derive(Accounts)]
pub struct Deposit<'info> {
    #[account(mut)]
    pub user: Signer<'info>,

    /// The RAIKU token mint - validated against compile-time constant
    #[account(address = RAIKU_MINT)]
    pub raiku_mint: Account<'info, Mint>,

    /// User's RAIKU token account
    #[account(
        mut,
        associated_token::mint = raiku_mint,
        associated_token::authority = user
    )]
    pub user_token_account: Account<'info, TokenAccount>,

    /// User's vault PDA - stores deposit state
    #[account(
        init_if_needed,
        payer = user,
        space = UserVault::DISCRIMINATOR.len() + UserVault::INIT_SPACE,
        seeds = [b"user-vault", user.key().as_ref()],
        bump
    )]
    pub user_vault: Account<'info, UserVault>,

    /// Vault's token account - holds the actual tokens
    #[account(
        init_if_needed,
        payer = user,
        associated_token::mint = raiku_mint,
        associated_token::authority = user_vault
    )]
    pub vault_token_account: Account<'info, TokenAccount>,

    pub token_program: Program<'info, Token>,
    // Needed for init_if_needed of vault_token_account
    pub associated_token_program: Program<'info, AssociatedToken>,
    // Needed for init_if_needed calls to create new accounts
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
#[instruction(user_pubkey: Pubkey, amount: u64)]
pub struct SettlePayment<'info> {
    /// Marketplace service authority - must match MARKETPLACE_SERVICE_AUTHORITY
    #[account(mut)]
    pub marketplace_authority: Signer<'info>,

    /// The RAIKU token mint - validated against compile-time constant
    #[account(address = RAIKU_MINT)]
    pub raiku_mint: Account<'info, Mint>,

    /// User's vault PDA - must exist and have sufficient balance
    #[account(
        mut,
        seeds = [b"user-vault", user_pubkey.as_ref()],
        bump,
        constraint = user_vault.owner == user_pubkey @ ErrorCode::InvalidVaultOwner
    )]
    pub user_vault: Account<'info, UserVault>,

    /// Vault's token account - source of the transfer
    #[account(
        mut,
        associated_token::mint = raiku_mint,
        associated_token::authority = user_vault
    )]
    pub vault_token_account: Account<'info, TokenAccount>,

    /// Treasury token account - destination of the transfer
    /// Validated against TREASURY_ACCOUNTS[0]
    #[account(
        mut,
        address = TREASURY_ACCOUNTS[0],
        token::mint = raiku_mint
    )]
    pub treasury_token_account: Account<'info, TokenAccount>,

    pub token_program: Program<'info, Token>,
}

/// Per-user vault account that tracks deposited tokens
#[account]
#[derive(InitSpace)]
pub struct UserVault {
    /// Owner of this vault
    pub owner: Pubkey,
    /// Total amount deposited
    pub deposited_amount: u64,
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
