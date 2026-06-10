#![no_std]

use bytemuck::{Pod, Zeroable};
use geppetto::prelude::*;
use pinocchio::{
    cpi::Signer, error::ProgramError, instruction::seeds, program_entrypoint, AccountView,
    ProgramResult,
};
use pinocchio_system::instructions::{CreateAccount, Transfer};
use raiku_programs_meta::escrow_contract;
use raiku_types::currency::{lamports, Lamports};
use solana_address::Address;
use solana_sysvar::{clock::Clock, epoch_schedule::EpochSchedule, Sysvar};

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

/// Verifies that the given pubkey is one of the 8 valid tip-payment PDAs
fn is_valid_tip_payment_pda(account: &Address) -> bool {
    raiku_programs_meta::TIP_ACCOUNTS.iter().any(|pda| pda.0.as_array() == account.as_array())
}

program_entrypoint!(process_instruction);

pub enum EscrowError {
    AlreadyClosing,
    InvalidVaultOwner,
    PrematureClosure,
    NotClosing,
}

impl Into<u32> for EscrowError {
    fn into(self) -> u32 {
        match self {
            EscrowError::AlreadyClosing => 1,
            EscrowError::InvalidVaultOwner => 2,
            EscrowError::NotClosing => 6007,
            EscrowError::PrematureClosure => 6008,
        }
    }
}

#[repr(C)]
#[derive(Zeroable, Pod, Clone, Copy)]
pub struct VaultData {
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

    fn invoke(self: Self, id: &Address, accounts: &mut [AccountView]) -> ProgramResult {
        let [user, vault, ..] = accounts else {
            return Err(ProgramError::NotEnoughAccountKeys);
        };

        if self.amount < MIN_DEPOSIT {
            // log!("ERROR: Escrow deposit amount must be at least {}", MIN_DEPOSIT);
            return Err(ProgramError::InsufficientFunds);
        } else if vault.data_len() == 0 {
            let bump = &[self.bump as u8];
            let seeds = seeds!(b"user-vault", user.address().as_ref(), bump);
            let signers = [Signer::from(&seeds)];

            const SPACE: usize = core::mem::size_of::<VaultData>();

            CreateAccount {
                to: vault,
                space: SPACE as u64,
                owner: id,
                from: user,
                lamports: self.amount.lamports(),
            }
            .invoke_signed(&signers)?;

            *vault.data_mut()? = VaultData { owner: *user.address(), closing_epoch: NOT_CLOSING };
            Ok(())
        } else {
            Transfer { to: vault, from: user, lamports: self.amount.lamports() }.invoke()?;
            // cancel account closure
            vault.data_mut::<VaultData>()?.closing_epoch = NOT_CLOSING;
            Ok(())
        }
    }
}

#[repr(C)]
#[derive(Zeroable, Pod, Clone, Copy)]
pub struct SettlePayment {
    pub slot: u64,
    pub nonce: u64,
    pub amount: Lamports,
}

impl Instruction for SettlePayment {
    fn discriminator(&self) -> [u8; 8] {
        escrow_contract::instructions::settle_payment::DISCRIMINATOR
    }

    fn invoke(self: Self, _id: &Address, accounts: &mut [AccountView]) -> ProgramResult {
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
                .checked_sub(self.amount.lamports())
                .ok_or(ProgramError::InsufficientFunds)?,
        );
        tip_account.set_lamports(tip_account.lamports() + self.amount.lamports());

        // log!("Settled {} lamports from user to tip account", self.amount_lamports);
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

    fn invoke(self: Self, _id: &Address, accounts: &mut [AccountView]) -> ProgramResult {
        let [user, vault, ..] = accounts else {
            return Err(ProgramError::NotEnoughAccountKeys);
        };

        let mut vault_data = vault.data_mut::<VaultData>()?;

        if vault_data.owner != *user.address() {
            return Err(ProgramError::Custom(EscrowError::InvalidVaultOwner.into()));
        }

        if vault_data.closing_epoch != NOT_CLOSING {
            return Err(ProgramError::Custom(EscrowError::AlreadyClosing.into()));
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

    fn invoke(self: Self, _id: &Address, accounts: &mut [AccountView]) -> ProgramResult {
        let [user, vault, ..] = accounts else {
            return Err(ProgramError::NotEnoughAccountKeys);
        };

        {
            let vault_data = vault.data::<VaultData>()?;
            if vault_data.owner != *user.address() {
                return Err(ProgramError::Custom(EscrowError::InvalidVaultOwner.into()));
            }

            let clock = Clock::get()?;
            let epoch_schedule = EpochSchedule::get()?;

            if vault_data.closing_epoch >= clock.epoch {
                if vault_data.closing_epoch == NOT_CLOSING {
                    return Err(ProgramError::Custom(EscrowError::NotClosing.into()));
                } else {
                    return Err(ProgramError::Custom(EscrowError::PrematureClosure.into()));
                }
            } else if vault_data.closing_epoch + 1 == clock.epoch {
                // very next epoch, careful!
                let epoch_start_slot = epoch_schedule.get_first_slot_in_epoch(clock.epoch);
                let slots_into_epoch = clock.slot.saturating_sub(epoch_start_slot);
                if slots_into_epoch > CLOSURE_SETTLEMENT_SLOTS {
                    return Err(ProgramError::Custom(EscrowError::PrematureClosure.into()));
                }
            }
        }

        let user_balance = user.lamports();
        let vault_balance = vault.lamports();

        vault.set_lamports(0);
        user.set_lamports(user_balance + vault_balance);

        Ok(())
    }
}

pub fn process_instruction(
    id: &Address,
    accounts: &mut [AccountView],
    data: &[u8],
) -> ProgramResult {
    None.or_else(|| Deposit::try_invoke(id, accounts, data))
        .or_else(|| SettlePayment::try_invoke(id, accounts, data))
        .or_else(|| InitiateClosure::try_invoke(id, accounts, data))
        .or_else(|| FinalizeClosure::try_invoke(id, accounts, data))
        .unwrap_or(Err(ProgramError::InvalidInstructionData))
}
