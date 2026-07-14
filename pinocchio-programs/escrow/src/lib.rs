#![no_std]

use core::mem::size_of;

use bytemuck::{Pod, Zeroable};
use geppetto::prelude::*;
use pinocchio::{
    cpi::Signer, default_panic_handler, error::ProgramError, instruction::seeds, no_allocator,
    program_entrypoint, AccountView, ProgramResult,
};
use pinocchio_system::instructions::{Assign, CreateAccount, Transfer};
use raiku_programs_meta::escrow_contract;
use raiku_types::currency::{lamports, Lamports};
use solana_address::{address_eq, Address};
#[allow(unused)]
use solana_program_log::log;
use solana_sysvar::{clock::Clock, epoch_schedule::EpochSchedule, rent::Rent, Sysvar};

/// The number of lamports in a single SOL.
/// This constant exists in `spl-tokens` but not in anchor_lang, so just define it.
pub const LAMPORTS_PER_SOL: u64 = 1_000_000_000;

/// The minimum amount of SOL that can be deposited.
/// Currently the minimum is 1/100 of a SOL.
pub const MIN_DEPOSIT: Lamports = lamports(LAMPORTS_PER_SOL / 100);

/// Use to mark None without extra byte budget
pub const NOT_CLOSING: u64 = u64::MAX;

/// Number of slots into the next epoch that must have elapsed before a closure
/// can be finalized. This gives time for any settlements that were submitted near
/// the epoch boundary to land on-chain before funds are released.
pub const CLOSURE_SETTLEMENT_SLOTS: u64 = 256;

program_entrypoint!(process_instruction);
no_allocator!();
default_panic_handler!();

/// Verifies that the given pubkey is one of the 8 valid tip-payment PDAs
fn is_valid_tip_payment_pda(account: &Address) -> bool {
    raiku_programs_meta::TIP_ACCOUNTS.iter().any(|pda| address_eq(&pda.0, account))
}

#[repr(u32)]
pub enum EscrowError {
    InvalidTipAccount = 6002,
    InvalidVaultOwner = 6004,
    AlreadyClosing = 6006,
    NotClosing = 6007,
    PrematureClosure = 6008,
    InsufficientVaultBalanceForRent = 6013,
}

#[repr(C)]
#[derive(Zeroable, Pod, Clone, Copy)]
pub struct VaultData {
    pub disc: [u8; 8],
    pub owner: Address,
    pub closing_epoch: u64,
}

#[repr(C)]
#[derive(Pod, Zeroable, Clone, Copy)]
pub struct Deposit {
    pub amount: Lamports,
    pub bump: u64,
}

impl Instruction for Deposit {
    fn discriminator(&self) -> [u8; 8] {
        escrow_contract::instructions::deposit::DISCRIMINATOR
    }

    fn invoke(self: Self, program_id: &Address, accounts: &mut [AccountView]) -> ProgramResult {
        let [user, vault, _system] = accounts else {
            return Err(ProgramError::NotEnoughAccountKeys);
        };

        if self.amount < MIN_DEPOSIT {
            return Err(ProgramError::InsufficientFunds);
        }

        if !vault.owned_by(program_id) {
            let bump = &[self.bump as u8];
            let seeds = seeds!(b"user-vault", user.address().as_ref(), bump);
            let signers = [Signer::from(&seeds)];

            if vault.lamports() == 0 {
                CreateAccount {
                    to: vault,
                    space: size_of::<VaultData>() as u64,
                    owner: program_id,
                    from: user,
                    lamports: self.amount.lamports(),
                }
                .invoke_signed(&signers)?;
            } else {
                Assign { account: vault, owner: program_id }.invoke_signed(&signers)?;
                Transfer { from: user, to: vault, lamports: self.amount.lamports() }.invoke()?;
                unsafe { (*vault.account_mut_ptr()).data_len = size_of::<VaultData>() as u64 }
            }
            // Freshly created/reassigned accounts
            *vault.data_mut()? = VaultData {
                disc: raiku_programs_meta::escrow_contract::accounts::UserVault::DISCRIMINATOR,
                owner: *user.address(),
                closing_epoch: NOT_CLOSING,
            };
        } else {
            if !address_eq(&vault.data::<VaultData>()?.owner, user.address()) {
                return Err(ProgramError::Custom(EscrowError::InvalidVaultOwner as u32));
            }
            Transfer { from: user, to: vault, lamports: self.amount.lamports() }.invoke()?;
            vault.data_mut::<VaultData>()?.closing_epoch = NOT_CLOSING;
        }
        Ok(())
    }
}

#[repr(C)]
#[derive(Zeroable, Pod, Clone, Copy)]
pub struct SettlePayment {
    pub slot: u64,
    pub nonce: u64,
    pub amount: Lamports,
    pub fee: Lamports,
}

impl Instruction for SettlePayment {
    fn discriminator(&self) -> [u8; 8] {
        escrow_contract::instructions::settle_payment::DISCRIMINATOR
    }

    fn invoke(self: Self, program_id: &Address, accounts: &mut [AccountView]) -> ProgramResult {
        let [user, vault, tip_account, marketplace_signer] = accounts else {
            return Err(ProgramError::NotEnoughAccountKeys);
        };
        if !is_valid_tip_payment_pda(tip_account.address()) {
            return Err(ProgramError::Custom(EscrowError::InvalidTipAccount as u32));
        }
        if !vault.owned_by(program_id) {
            return Err(ProgramError::Custom(EscrowError::InvalidVaultOwner as u32));
        }
        if !address_eq(&vault.data::<VaultData>()?.owner, user.address()) {
            return Err(ProgramError::Custom(EscrowError::InvalidVaultOwner as u32));
        }
        if !user.is_signer() {
            return Err(ProgramError::MissingRequiredSignature);
        }
        // Recipient identity is not enforced on-chain: the fee is reimbursed
        // from the signing user's own vault, so the co-signature only proves
        // the recipient consented to act as fee payer.
        if !marketplace_signer.is_signer() {
            return Err(ProgramError::MissingRequiredSignature);
        }

        // Debit the vault for the bid amount plus the reimbursed network fee.
        let new_vault_balance = vault
            .lamports()
            .checked_sub(self.amount.lamports())
            .and_then(|balance| balance.checked_sub(self.fee.lamports()))
            .ok_or(ProgramError::InsufficientFunds)?;

        // The account balance must be either zero or at least minimum balance for rent
        if new_vault_balance > 0 {
            let min = Rent::get()?.minimum_balance(core::mem::size_of::<VaultData>());
            if new_vault_balance < min {
                return Err(ProgramError::Custom(
                    EscrowError::InsufficientVaultBalanceForRent as u32,
                ));
            }
        }

        vault.set_lamports(new_vault_balance);
        tip_account.set_lamports(tip_account.lamports() + self.amount.lamports());
        marketplace_signer.set_lamports(marketplace_signer.lamports() + self.fee.lamports());

        Ok(())
    }
}

#[repr(C)]
#[derive(Zeroable, Pod, Clone, Copy)]
pub struct InitiateClosure;

impl Instruction for InitiateClosure {
    fn discriminator(&self) -> [u8; 8] {
        escrow_contract::instructions::initiate_closure::DISCRIMINATOR
    }

    fn invoke(self: Self, program_id: &Address, accounts: &mut [AccountView]) -> ProgramResult {
        let [user, vault] = accounts else {
            return Err(ProgramError::NotEnoughAccountKeys);
        };
        if !user.is_signer() {
            return Err(ProgramError::MissingRequiredSignature);
        }
        if !vault.owned_by(program_id) {
            return Err(ProgramError::Custom(EscrowError::InvalidVaultOwner as u32));
        }

        let mut vault_data = vault.data_mut::<VaultData>()?;

        if !address_eq(&vault_data.owner, user.address()) {
            return Err(ProgramError::Custom(EscrowError::InvalidVaultOwner as u32));
        }

        if vault_data.closing_epoch != NOT_CLOSING {
            return Err(ProgramError::Custom(EscrowError::AlreadyClosing as u32));
        }

        let clock = Clock::get()?;

        vault_data.closing_epoch = clock.epoch;

        Ok(())
    }
}

#[repr(C)]
#[derive(Zeroable, Pod, Clone, Copy)]
pub struct FinalizeClosure;

impl Instruction for FinalizeClosure {
    fn discriminator(&self) -> [u8; 8] {
        escrow_contract::instructions::finalize_closure::DISCRIMINATOR
    }

    fn invoke(self: Self, program_id: &Address, accounts: &mut [AccountView]) -> ProgramResult {
        let [user, vault] = accounts else {
            return Err(ProgramError::NotEnoughAccountKeys);
        };
        if !user.is_signer() {
            return Err(ProgramError::MissingRequiredSignature);
        }
        if !vault.owned_by(program_id) {
            return Err(ProgramError::Custom(EscrowError::InvalidVaultOwner as u32));
        }

        {
            let vault_data = vault.data::<VaultData>()?;
            if !address_eq(&vault_data.owner, user.address()) {
                return Err(ProgramError::Custom(EscrowError::InvalidVaultOwner as u32));
            }

            let clock = Clock::get()?;

            if vault_data.closing_epoch >= clock.epoch {
                if vault_data.closing_epoch == NOT_CLOSING {
                    return Err(ProgramError::Custom(EscrowError::NotClosing as u32));
                } else {
                    return Err(ProgramError::Custom(EscrowError::PrematureClosure as u32));
                }
            } else if vault_data.closing_epoch + 1 == clock.epoch {
                // Very next epoch, disallow closing before SETTLEMENT_SLOTS has passed
                let epoch_schedule = EpochSchedule::get()?;
                let epoch_start_slot = epoch_schedule.get_first_slot_in_epoch(clock.epoch);
                let slots_into_epoch = clock.slot.saturating_sub(epoch_start_slot);

                if slots_into_epoch < CLOSURE_SETTLEMENT_SLOTS {
                    return Err(ProgramError::Custom(EscrowError::PrematureClosure as u32));
                }
            }
        }

        let user_balance = user.lamports();
        let vault_balance = vault.lamports();

        user.set_lamports(user_balance + vault_balance);
        vault.close()?;

        Ok(())
    }
}

pub fn process_instruction(
    program_id: &Address,
    accounts: &mut [AccountView],
    data: &[u8],
) -> ProgramResult {
    None.or_else(|| Deposit::try_invoke(program_id, accounts, data))
        .or_else(|| SettlePayment::try_invoke(program_id, accounts, data))
        .or_else(|| InitiateClosure::try_invoke(program_id, accounts, data))
        .or_else(|| FinalizeClosure::try_invoke(program_id, accounts, data))
        .unwrap_or(Err(ProgramError::InvalidInstructionData))
}
