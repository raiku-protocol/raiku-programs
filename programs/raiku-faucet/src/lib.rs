use anchor_lang::{prelude::*, system_program, Discriminator};
use anchor_spl::{
    associated_token::AssociatedToken,
    token::{self, Mint, Token, TokenAccount, Transfer},
};

declare_id!("9grwDX9kJMcjYmKxRgHGWUkHeQ6JAf2A3oBb8waNUSwZ");

/// The authorized RAIKU token mint address
/// Update this address before deploying.
pub const RAIKU_MINT: Pubkey =
    Pubkey::from_str_const("4HRHyxfA44mNwzAkcqpGjcnibLe9HDnaGCcxuh7TL1Xx");

/// Seeds for the faucet PDA
pub const FAUCET_SEED: &[u8] = b"faucet";

#[program]
pub mod raiku_faucet {
    use super::*;

    /// Initializes the faucet PDA and its token account
    /// Call once, then mint RAIKU tokens to faucet_token_account to top it up
    pub fn initialize(ctx: Context<Initialize>) -> Result<()> {
        msg!("Faucet initialized");
        msg!(
            "Faucet token account: {}",
            ctx.accounts.faucet_token_account.key()
        );
        Ok(())
    }

    /// Swaps SOL for RAIKU tokens at 1:1 ratio
    /// User sends `amount` lamports of SOL and receives `amount` RAIKU tokens
    pub fn swap(ctx: Context<Swap>, amount: u64) -> Result<()> {
        require!(amount > 0, ErrorCode::InvalidAmount);

        require!(
            ctx.accounts.faucet_token_account.amount >= amount,
            ErrorCode::InsufficientFaucetBalance
        );

        // Transfer SOL from user to faucet PDA
        let cpi_context = CpiContext::new(
            ctx.accounts.system_program.to_account_info(),
            system_program::Transfer {
                from: ctx.accounts.user.to_account_info(),
                to: ctx.accounts.faucet.to_account_info(),
            },
        );
        system_program::transfer(cpi_context, amount)?;

        // Transfer RAIKU tokens from faucet to user
        let seeds = &[FAUCET_SEED, &[ctx.bumps.faucet]];
        let signer_seeds = &[&seeds[..]];

        let cpi_accounts = Transfer {
            from: ctx.accounts.faucet_token_account.to_account_info(),
            to: ctx.accounts.user_token_account.to_account_info(),
            authority: ctx.accounts.faucet.to_account_info(),
        };

        let cpi_ctx = CpiContext::new_with_signer(
            ctx.accounts.token_program.to_account_info(),
            cpi_accounts,
            signer_seeds,
        );

        token::transfer(cpi_ctx, amount)?;

        msg!("Swapped {} lamports SOL for {} RAIKU tokens", amount, amount);

        Ok(())
    }
}

#[derive(Accounts)]
pub struct Initialize<'info> {
    #[account(mut)]
    pub payer: Signer<'info>,

    #[account(address = RAIKU_MINT)]
    pub raiku_mint: Account<'info, Mint>,

    #[account(
        init,
        payer = payer,
        space = Faucet::DISCRIMINATOR.len() + Faucet::INIT_SPACE,
        seeds = [FAUCET_SEED],
        bump
    )]
    pub faucet: Account<'info, Faucet>,

    #[account(
        init,
        payer = payer,
        associated_token::mint = raiku_mint,
        associated_token::authority = faucet
    )]
    pub faucet_token_account: Account<'info, TokenAccount>,

    pub token_program: Program<'info, Token>,
    pub associated_token_program: Program<'info, AssociatedToken>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct Swap<'info> {
    #[account(mut)]
    pub user: Signer<'info>,

    #[account(address = RAIKU_MINT)]
    pub raiku_mint: Account<'info, Mint>,

    #[account(
        mut,
        seeds = [FAUCET_SEED],
        bump
    )]
    pub faucet: Account<'info, Faucet>,

    #[account(
        mut,
        associated_token::mint = raiku_mint,
        associated_token::authority = faucet
    )]
    pub faucet_token_account: Account<'info, TokenAccount>,

    #[account(
        init_if_needed,
        payer = user,
        associated_token::mint = raiku_mint,
        associated_token::authority = user
    )]
    pub user_token_account: Account<'info, TokenAccount>,

    pub token_program: Program<'info, Token>,
    pub associated_token_program: Program<'info, AssociatedToken>,
    pub system_program: Program<'info, System>,
}

/// Faucet state - exists to receive SOL and sign token transfers
#[account]
#[derive(InitSpace)]
pub struct Faucet {}

#[error_code]
pub enum ErrorCode {
    #[msg("Amount must be greater than zero")]
    InvalidAmount,
    #[msg("Faucet does not have enough RAIKU tokens")]
    InsufficientFaucetBalance,
}
