use anchor_lang::{
    prelude::*, solana_program::sysvar::instructions as ix_sysvar, system_program, Discriminator,
};
use bytemuck::{Pod, Zeroable};
use solana_sdk_ids::ed25519_program;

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

/// Number of slots a user signature remains valid (matches LOOKAHEAD_SLOTS)
pub const SIGNATURE_EXPIRY_SLOTS: u64 = LOOKAHEAD_SLOTS;

/// Message size for settle_payment_v2: slot(8) + cus(8) + price_per_cu(8) + nonce(4) = 28 bytes
pub const SETTLE_V2_MESSAGE_LEN: usize = 28;

/// Tolerance for future slot (clock skew protection)
pub const MAX_FUTURE_SLOT_TOLERANCE: u64 = 5;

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

    /// Settles payment with dual authorization: marketplace authority + user's Ed25519 signature.
    /// The user signs a message containing: slot || cus || price_per_cu || nonce (all
    /// little-endian). Amount is calculated as cus * price_per_cu.
    /// Only callable by the marketplace service authority.
    pub fn settle_payment_v2(
        ctx: Context<SettlePaymentV2>,
        user_pubkey: Pubkey,
        slot: u64,
        cus: u64,
        price_per_cu: u64,
        nonce: u32,
    ) -> Result<()> {
        require!(
            ctx.accounts.marketplace_authority.key() == MARKETPLACE_SERVICE_AUTHORITY,
            ErrorCode::UnauthorizedMarketplace
        );
        let current_slot = Clock::get().expect("Should be able to get the clock").slot;
        // Clock skew protection
        require!(
            slot <= current_slot.saturating_add(MAX_FUTURE_SLOT_TOLERANCE),
            ErrorCode::SlotTooFarInFuture
        );
        require!(
            slot.saturating_add(SIGNATURE_EXPIRY_SLOTS) >= current_slot,
            ErrorCode::SignatureExpired
        );

        // Load and verify Ed25519 instruction (must be at index 0, before this instruction)
        let ed25519_data =
            verify_ed25519_instruction(&ctx.accounts.instruction_sysvar, 0, SETTLE_V2_MESSAGE_LEN)?;

        require!(ed25519_data.signer_pubkey == user_pubkey, ErrorCode::SignerMismatch);
        require!(
            ed25519_data.signer_pubkey == ctx.accounts.user_vault.owner,
            ErrorCode::SignerMismatch
        );

        let mut expected_message = Vec::with_capacity(SETTLE_V2_MESSAGE_LEN);
        expected_message.extend_from_slice(&slot.to_le_bytes());
        expected_message.extend_from_slice(&cus.to_le_bytes());
        expected_message.extend_from_slice(&price_per_cu.to_le_bytes());
        expected_message.extend_from_slice(&nonce.to_le_bytes());
        require!(
            ed25519_data.message == expected_message,
            ErrorCode::InvalidEd25519InstructionData
        );

        let amount = cus.checked_mul(price_per_cu).ok_or(ErrorCode::Overflow)?;
        require!(amount > 0, ErrorCode::ZeroSettlement);

        let vault_account_info = ctx.accounts.user_vault.to_account_info();
        let treasury_account_info = ctx.accounts.treasury_account.to_account_info();

        let vault_lamports_initial = vault_account_info.lamports();
        let treasury_lamports_initial = treasury_account_info.lamports();

        **vault_account_info.lamports.borrow_mut() =
            vault_lamports_initial.checked_sub(amount).ok_or(ErrorCode::InsufficientBalance)?;
        **treasury_account_info.lamports.borrow_mut() =
            treasury_lamports_initial.checked_add(amount).ok_or(ErrorCode::Overflow)?;

        msg!(
            "Settled payment v2 of {} lamports from user {} (slot={}, cus={}, price_per_cu={}, nonce={})",
            amount,
            user_pubkey,
            slot,
            cus,
            price_per_cu,
            nonce
        );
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

#[derive(Accounts)]
#[instruction(user_pubkey: Pubkey, slot: u64, cus: u64, price_per_cu: u64, nonce: u32)]
pub struct SettlePaymentV2<'info> {
    /// Marketplace service authority - must match MARKETPLACE_SERVICE_AUTHORITY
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
    /// CHECK: The address is checked against a specific whitelist, and is only used to receive
    /// SOL.
    #[account(
        mut,
        address = TREASURY_ACCOUNTS[0],
    )]
    pub treasury_account: AccountInfo<'info>,

    /// Instructions sysvar for Ed25519 introspection
    /// CHECK: This is the instructions sysvar, address is validated by constraint
    #[account(address = ix_sysvar::ID)]
    pub instruction_sysvar: AccountInfo<'info>,

    /// The Solana System Program
    pub system_program: Program<'info, System>,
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
    #[msg("Invalid Ed25519 program ID")]
    InvalidEd25519Program,
    #[msg("Invalid Ed25519 instruction data")]
    InvalidEd25519InstructionData,
    #[msg("Ed25519 signer does not match vault owner")]
    SignerMismatch,
    #[msg("Signature has expired (slot too old)")]
    SignatureExpired,
    #[msg("Missing Ed25519 signature verification instruction")]
    MissingEd25519Instruction,
    #[msg("Slot is too far in the future")]
    SlotTooFarInFuture,
}

/// Parsed Ed25519 instruction data
struct Ed25519InstructionData {
    pub signer_pubkey: Pubkey,
    pub message: Vec<u8>,
}

/// Ed25519 signature verification offsets as stored in the Ed25519Program instruction data.
/// Uses bytemuck for zero-copy parsing directly from instruction bytes.
///
/// Layout (14 bytes total):
/// - signature_offset: u16 - offset to 64-byte signature
/// - signature_instruction_index: u16 - instruction index containing signature
/// - public_key_offset: u16 - offset to 32-byte public key
/// - public_key_instruction_index: u16 - instruction index containing public key
/// - message_data_offset: u16 - offset to message bytes
/// - message_data_size: u16 - length of message
/// - message_instruction_index: u16 - instruction index containing message
#[derive(Debug, Clone, Copy, Zeroable, Pod)]
#[repr(C)]
pub struct Ed25519SignatureOffsets {
    pub signature_offset: u16,
    pub signature_instruction_index: u16,
    pub public_key_offset: u16,
    pub public_key_instruction_index: u16,
    pub message_data_offset: u16,
    pub message_data_size: u16,
    pub message_instruction_index: u16,
}

/// Size of the Ed25519SignatureOffsets struct (14 bytes)
const ED25519_SIGNATURE_OFFSETS_SIZE: usize = std::mem::size_of::<Ed25519SignatureOffsets>();
/// Ed25519 signature size in bytes
const ED25519_SIGNATURE_SIZE: usize = 64;
/// Ed25519 public key size in bytes
const ED25519_PUBKEY_SIZE: usize = 32;
/// Offset where signature offsets begin (after num_signatures byte and padding byte)
const ED25519_OFFSETS_START: usize = 2;

/// Verifies Ed25519 instruction at given index, returns signer pubkey and message.
///
/// The Ed25519Program instruction data format is:
/// - 1 byte: number of signatures
/// - 1 byte: padding
/// - For each signature: Ed25519SignatureOffsets (14 bytes)
/// - Followed by: signature (64 bytes), pubkey (32 bytes), message (variable)
///
/// Reference: <https://github.com/drift-labs/protocol-v2/blob/master/programs/drift/src/validation/sig_verification.rs>
fn verify_ed25519_instruction(
    ix_sysvar: &AccountInfo,
    expected_ix_index: usize,
    expected_message_len: usize,
) -> Result<Ed25519InstructionData> {
    // Load the instruction at the expected index
    let ix =
        ix_sysvar::load_instruction_at_checked(expected_ix_index, ix_sysvar).map_err(|_| {
            msg!("Failed to load instruction at index {}", expected_ix_index);
            ErrorCode::MissingEd25519Instruction
        })?;

    // Verify it's the Ed25519 program
    require!(ix.program_id == ed25519_program::id(), ErrorCode::InvalidEd25519Program);

    let ix_data = &ix.data;

    // Minimum length: num_sigs(1) + padding(1) + offsets(14) + sig(64) + pubkey(32) + message
    let min_len = ED25519_OFFSETS_START +
        ED25519_SIGNATURE_OFFSETS_SIZE +
        ED25519_SIGNATURE_SIZE +
        ED25519_PUBKEY_SIZE +
        expected_message_len;
    require!(ix_data.len() >= min_len, ErrorCode::InvalidEd25519InstructionData);

    // First byte is number of signatures (should be 1)
    let num_signatures = ix_data[0];
    require!(num_signatures == 1, ErrorCode::InvalidEd25519InstructionData);

    // Parse offsets using bytemuck zero-copy cast
    let offsets_end = ED25519_OFFSETS_START + ED25519_SIGNATURE_OFFSETS_SIZE;
    let offsets: &Ed25519SignatureOffsets =
        bytemuck::try_from_bytes(&ix_data[ED25519_OFFSETS_START..offsets_end])
            .map_err(|_| ErrorCode::InvalidEd25519InstructionData)?;

    let signature_offset = offsets.signature_offset as usize;
    let pubkey_offset = offsets.public_key_offset as usize;
    let message_offset = offsets.message_data_offset as usize;
    let message_size = offsets.message_data_size as usize;

    // Validate offsets and sizes
    require!(
        signature_offset + ED25519_SIGNATURE_SIZE <= ix_data.len(),
        ErrorCode::InvalidEd25519InstructionData
    );
    require!(
        pubkey_offset + ED25519_PUBKEY_SIZE <= ix_data.len(),
        ErrorCode::InvalidEd25519InstructionData
    );
    require!(
        message_offset + message_size <= ix_data.len(),
        ErrorCode::InvalidEd25519InstructionData
    );
    require!(message_size == expected_message_len, ErrorCode::InvalidEd25519InstructionData);

    // Extract pubkey and message
    let pubkey_bytes: [u8; 32] = ix_data[pubkey_offset..pubkey_offset + ED25519_PUBKEY_SIZE]
        .try_into()
        .map_err(|_| ErrorCode::InvalidEd25519InstructionData)?;
    let signer_pubkey = Pubkey::from(pubkey_bytes);

    let message = ix_data[message_offset..message_offset + message_size].to_vec();

    Ok(Ed25519InstructionData { signer_pubkey, message })
}
