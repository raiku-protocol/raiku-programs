#![no_std]

use bytemuck::{AnyBitPattern, Pod, Zeroable};
use pinocchio::{
    cpi::Signer, entrypoint, error::ProgramError, instruction::seeds, AccountView, Address,
    ProgramResult,
};
use pinocchio_system::instructions::{CreateAccount, Transfer};
use raiku_programs_meta::escrow_contract;
use solana_program_log::log;

mod helpers;
use helpers::*;

/// The number of lamports in a single SOL.
/// This constant exists in `spl-tokens` but not in anchor_lang, so just define it.
pub const LAMPORTS_PER_SOL: u64 = 1_000_000_000;

/// The minimum amount of SOL that can be deposited.
/// Currently the minimum is 1/100 of a SOL.
pub const MIN_DEPOSIT: u64 = LAMPORTS_PER_SOL / 100;

/// Verifies that the given pubkey is one of the 8 valid tip-payment PDAs
fn is_valid_tip_payment_pda(account: &Address) -> bool {
    for (pda, _) in raiku_programs_meta::TIP_ACCOUNTS.iter() {
        if pda.as_array() == account.as_array() {
            return true;
        }
    }
    false
}

entrypoint!(process_instruction);

#[repr(C)]
#[derive(Zeroable, Pod, Clone, Copy)]
struct VaultData {
    owner: Address,
    closing_epoch: u64,
}

#[repr(packed)]
#[derive(AnyBitPattern, Clone, Copy)]
struct Deposit {
    amount: u64,
    bump: [u8; 1],
}

impl Instruction for Deposit {
    const DISCRIMINATOR: [u8; 8] = escrow_contract::instructions::deposit::DISCRIMINATOR;

    fn invoke(self: Self, program_id: &Address, accounts: &mut [AccountView]) -> ProgramResult {
        let [user, vault, ..] = accounts else {
            return Err(ProgramError::NotEnoughAccountKeys);
        };

        if self.amount < MIN_DEPOSIT {
            log!("ERROR: Escrow deposit amount must be at least {}", MIN_DEPOSIT);
            return Err(ProgramError::InsufficientFunds);
        } else if vault.data_len() == 0 {
            let seeds = seeds!(b"user-vault", user.address().as_ref(), &self.bump);
            let signers = [Signer::from(&seeds)];

            const SPACE: usize = core::mem::size_of::<VaultData>();

            CreateAccount {
                to: vault,
                space: SPACE as u64,
                owner: program_id,
                from: user,
                lamports: self.amount,
            }
            .invoke_signed(&signers)?;

            *vault.data_mut()? = VaultData { owner: *user.address(), closing_epoch: 0 };
            Ok(())
        } else {
            Transfer { to: vault, from: user, lamports: self.amount }.invoke()?;
            Ok(())
        }
    }
}

#[repr(C)]
#[derive(Zeroable, Pod, Clone, Copy)]
struct SettlePayment {
    slot: u64,
    nonce: u64,
    amount_lamports: u64,
}

impl Instruction for SettlePayment {
    const DISCRIMINATOR: [u8; 8] = escrow_contract::instructions::settle_payment::DISCRIMINATOR;

    fn invoke(self: Self, _program_id: &Address, accounts: &mut [AccountView]) -> ProgramResult {
        let [user, vault, tip_account, ..] = accounts else {
            return Err(ProgramError::NotEnoughAccountKeys);
        };
        if !is_valid_tip_payment_pda(tip_account.address()) {
            return Err(ProgramError::InvalidAccountOwner);
        }
        if vault.data::<VaultData>()?.owner != *user.address() {
            return Err(ProgramError::InvalidAccountOwner);
        }

        vault.set_lamports(
            vault
                .lamports()
                .checked_sub(self.amount_lamports)
                .ok_or(ProgramError::InsufficientFunds)?,
        );
        tip_account.set_lamports(tip_account.lamports() + self.amount_lamports);

        log!("Settled {} lamports from user to tip account", self.amount_lamports);
        Ok(())
    }
}

pub fn process_instruction(
    program_id: &Address,
    accounts: &mut [AccountView],
    instruction_data: &[u8],
) -> ProgramResult {
    if let Some(deposit) = Deposit::from_data(instruction_data)? {
        deposit.invoke(program_id, accounts)?;
    } else if let Some(settle) = SettlePayment::from_data(instruction_data)? {
        settle.invoke(program_id, accounts)?;
    }

    Ok(())
}
