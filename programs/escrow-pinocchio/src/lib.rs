#![no_std]

use pinocchio::{
    cpi::{Seed, Signer},
    entrypoint, AccountView, Address, ProgramResult,
};
use pinocchio_system::instructions::CreateAccount;
use raiku_programs_meta::escrow_contract;
use solana_program_log::log;

entrypoint!(process_instruction);

#[repr(C)]
struct VaultData {
    owner: [u8; 32],
    closing_epoch: u64,
    bump: u8,
}

fn deposit(program_id: &Address, accounts: &mut [AccountView], data: &[u8]) {
    let (amount, rest) = data.split_at(8);
    let (bump, _rest) = rest.split_at(1);

    let amount: u64 = bytemuck::cast_slice(amount)[0];

    let user = accounts[0];
    let vault = accounts[1];

    if vault.data_len() == 0 {
        const SPACE: usize = core::mem::size_of::<VaultData>();

        let seeds =
            [Seed::from(b"user-vault"), Seed::from(user.address().as_ref()), Seed::from(bump)];
        let signers = [Signer::from(&seeds)];

        CreateAccount {
            to: &vault,
            space: SPACE as u64,
            owner: program_id,
            from: &user,
            lamports: amount,
        }
        .invoke_signed(&signers)
        .unwrap();
    }
}

pub fn process_instruction(
    program_id: &Address,
    accounts: &mut [AccountView],
    instruction_data: &[u8],
) -> ProgramResult {
    let (disc, data) = instruction_data.split_at(8);
    if disc == escrow_contract::instructions::deposit::DISCRIMINATOR {
        deposit(program_id, accounts, data)
    } else {
        log("error! error!");
    }

    Ok(())
}
