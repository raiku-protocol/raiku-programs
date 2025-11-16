use anchor_lang::{prelude::*, Discriminator};
use anchor_spl::{
    associated_token::AssociatedToken,
    token::{self, Mint, Token, TokenAccount, Transfer},
};

declare_id!("FMAiZQbHWMKtXQfvYfMzswQH5AmBggPFXYhSFnZTSqUS");

/// The authorized RAIKU token mint address
/// This is compiled into the program and cannot be changed after deployment.
/// Update this address before deploying to production.
pub const RAIKU_MINT: Pubkey =
    Pubkey::from_str_const("4HRHyxfA44mNwzAkcqpGjcnibLe9HDnaGCcxuh7TL1Xx");

#[program]
pub mod escrow_contract {
    use super::*;

    /// Deposits RAIKU tokens from user to their vault PDA
    pub fn deposit(ctx: Context<Deposit>, amount: u64) -> Result<()> {
        require!(amount > 0, ErrorCode::InvalidAmount);

        // Transfer tokens from user to vault
        let cpi_accounts = Transfer {
            from: ctx.accounts.user_token_account.to_account_info(),
            to: ctx.accounts.vault_token_account.to_account_info(),
            authority: ctx.accounts.user.to_account_info(),
        };

        let cpi_program = ctx.accounts.token_program.to_account_info();
        let cpi_ctx = CpiContext::new(cpi_program, cpi_accounts);

        token::transfer(cpi_ctx, amount)?;

        // Update vault state
        let vault = &mut ctx.accounts.user_vault;
        vault.owner = ctx.accounts.user.key();
        vault.deposited_amount =
            vault.deposited_amount.checked_add(amount).ok_or(ErrorCode::Overflow)?;

        msg!("Deposited {} RAIKU tokens to vault", amount);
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
<<<<<<< HEAD
        space = UserVault::DISCRIMINATOR.len() + UserVault::INIT_SPACE,
=======
        space = 8 + UserVault::INIT_SPACE,
>>>>>>> 6f99c46 (feat: deposit v1)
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
    #[msg("Amount must be greater than zero")]
    InvalidAmount,
    #[msg("Arithmetic overflow")]
    Overflow,
}
