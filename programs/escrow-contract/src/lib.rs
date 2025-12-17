use anchor_lang::{prelude::*, Discriminator, system_program};
use anchor_spl::{
    associated_token::AssociatedToken,
    // token::{self, Mint, Token, TokenAccount, Transfer},
};

declare_id!("FMAiZQbHWMKtXQfvYfMzswQH5AmBggPFXYhSFnZTSqUS");

/// The marketplace service authority - only this keypair can call settle_payment
/// Update this address before deploying to production.
pub const MARKETPLACE_SERVICE_AUTHORITY: Pubkey =
    Pubkey::from_str_const("7KBjjHSk8c92HHckyVH3Hq4bD5UwgB8t8TkoFSZkchjE");

//TODO Is this a PDA? Do I need to create a new different one.
/// Treasury token account for receiving settled payments
/// This is a SOL token account. Update this address before deploying to production.
pub const TREASURY_ACCOUNTS: [Pubkey; 1] = [
    // Corresponds to: BMLq2CbpEX8GtuiDVspUFKV3nqgppvpdzCSVu5ie3L5a
    Pubkey::from_str_const("2B2fgqbosRmRh5Jfee1CcguK748eHpMAATiJvBvT2xDa"),
];

#[program]
pub mod escrow_contract {
    use super::*;

    /// Deposits RAIKU tokens from user to their vault PDA
    pub fn deposit(ctx: Context<Deposit>, amount: u64) -> Result<()> {
        // TODO is it really necessary to check this? If a user wants to waste blockspace depositing zero sol, that's their business.
        // Putting the check here costs more CUs for every normal user.
        require!(amount > 0, ErrorCode::InvalidAmount);

        // Transfer SOL from user to vault
        let cpi_context = CpiContext::new(
            ctx.accounts.system_program.to_account_info(), 
            system_program::Transfer {
                from: ctx.accounts.user.to_account_info(),
                to: ctx.accounts.user_vault.to_account_info(),
            });
        system_program::transfer(cpi_context, amount)?;

        // Update the Vault PDA
        let vault = &mut ctx.accounts.user_vault;
        vault.owner = ctx.accounts.user.key();
        vault.deposited_amount =
            vault.deposited_amount.checked_add(amount).ok_or(ErrorCode::Overflow)?;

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
        require!(amount > 0, ErrorCode::InvalidAmount);

        let vault = &mut ctx.accounts.user_vault;

        //TODO we don't need two separate variants here. Either do the checking ourselves then use a simple `-`
        // or call checked_add and don't manually do the checking.
        require!(vault.deposited_amount >= amount, ErrorCode::InsufficientBalance);

        // Update the Vault PDA
        vault.deposited_amount =
            vault.deposited_amount.checked_sub(amount).ok_or(ErrorCode::Underflow)?;

        // Transfer tokens from vault to treasury using PDA signer
        let seeds = &[b"user-vault", user_pubkey.as_ref(), &[ctx.bumps.user_vault]];
        let signer_seeds = &[&seeds[..]];

        let cpi_accounts = system_program::Transfer {
            from: ctx.accounts.user_vault.to_account_info(),
            to: ctx.accounts.treasury_account.to_account_info(),
        };
        let cpi_context = CpiContext::new_with_signer(ctx.accounts.system_program.to_account_info(), cpi_accounts, signer_seeds);

        system_program::transfer(cpi_context, amount)?;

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

    //TODO Confirm understanding.
    // I think we don't need this because the vault account can directly hold SOL.
    /// Vault's token account - holds the actual tokens
    // #[account(
    //     init_if_needed,
    //     payer = user,
    //     associated_token::mint = raiku_mint,
    //     associated_token::authority = user_vault
    // )]
    // pub vault_token_account: Account<'info, TokenAccount>,

    // ///
    // pub token_program: Program<'info, Token>,
    
    //TODO do we still need this
    /// The Raiku token program - Needed for init_if_needed of vault_token_account
    pub associated_token_program: Program<'info, AssociatedToken>,
    
    /// The Solana System Program - Invoked by `init_if_needed` to create new accounts
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
#[instruction(user_pubkey: Pubkey, amount: u64)]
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

    // /// Vault's token account - source of the transfer
    // #[account(
    //     mut,
    //     associated_token::mint = raiku_mint,
    //     associated_token::authority = user_vault
    // )]
    // pub vault_token_account: Account<'info, TokenAccount>,

    /// Treasury token account - destination of the transfer
    /// Validated against TREASURY_ACCOUNTS[0]
    #[account(
        mut,
        address = TREASURY_ACCOUNTS[0],
        // token::mint = raiku_mint
    )]
    pub treasury_account: AccountInfo<'info>,

    /// The Solana System Program - Invoked by `init_if_needed` to create new accounts
    pub system_program: Program<'info, System>,
}

/// Per-user vault account that tracks deposited tokens
#[account]
#[derive(InitSpace)]
pub struct UserVault {
    /// Owner of this vault
    pub owner: Pubkey,
    //TODO confirm understanding.
    // I believe this field is no longer necessary because we are using SOL.
    // Each account can hold sol and has a `lamports` field already
    /// Total amount deposited
    pub deposited_amount: u64,
}

#[error_code]
pub enum ErrorCode {
    #[msg("Amount must be greater than zero")]
    InvalidAmount,
    #[msg("Arithmetic overflow")]
    Overflow,
    //TODO I believe this variant can be removed.
    #[msg("Arithmetic underflow")]
    Underflow,
    #[msg("Unauthorized: only marketplace service can call this instruction")]
    UnauthorizedMarketplace,
    #[msg("Insufficient balance in vault")]
    InsufficientBalance,
    #[msg("Vault owner does not match expected user")]
    InvalidVaultOwner,
}
