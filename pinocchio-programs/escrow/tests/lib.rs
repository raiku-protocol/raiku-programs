#![cfg(test)]
use geppetto::{
    test::{Context, TestCase, Version},
    InstructionExt,
};
pub use raiku_programs_meta as meta;
use raiku_types::currency::{lamports, Lamports};
use solana_address::Address;
use solana_keypair::Keypair;
use solana_signer::Signer;
use solana_system_program;
use solana_transaction::{AccountMeta, Transaction};

pub struct TestDeposit;

fn deposit_to_vault(context: &mut Context, account: &Keypair, amount: Lamports) -> Address {
    let (vault, vault_bump) = Address::find_program_address(
        &[b"user-vault", account.pubkey().as_ref()],
        &meta::escrow_contract::PROGRAM_ID,
    );

    let tx = Transaction::new_signed_with_payer(
        &[escrow::Deposit { amount, bump: vault_bump as u64 }.as_instruction(
            meta::escrow_contract::PROGRAM_ID,
            vec![
                AccountMeta::new(account.pubkey(), true),
                AccountMeta::new(vault, false),
                AccountMeta::new_readonly(solana_system_program::id(), false),
            ],
        )],
        Some(&account.pubkey()),
        &[&account],
        context.svm.latest_blockhash(),
    );

    context.transact(tx).unwrap();

    vault
}

fn settle_payment(
    context: &mut Context,
    amount: Lamports,
    user: &Keypair,
    vault: Address,
    tip_account: Address,
) {
    let tx = Transaction::new_signed_with_payer(
        &[escrow::SettlePayment { amount, slot: 0, nonce: 0 }.as_instruction(
            meta::escrow_contract::PROGRAM_ID,
            vec![
                AccountMeta::new(user.pubkey(), true),
                AccountMeta::new(vault, false),
                AccountMeta::new(tip_account, false),
                AccountMeta::new_readonly(solana_system_program::id(), false),
            ],
        )],
        Some(&user.pubkey()),
        &[&user],
        context.svm.latest_blockhash(),
    );

    context.transact(tx).expect("fueil");
}

impl TestCase for TestDeposit {
    const LABEL: &str = "deposit";

    fn run(mut context: Context) {
        let amount = lamports(100_000_000);
        let alice = context.initialized_account();

        {
            let ac = context.svm.get_account(&alice.pubkey()).unwrap();
            assert_eq!(ac.lamports, Context::AIRDROP.lamports());
        }

        let vault = deposit_to_vault(&mut context, &alice, amount);

        {
            let vault_account = context.svm.get_account(&vault).unwrap();

            if let Version::Pinocchio = context.version {
                assert!(vault_account.lamports == amount.lamports());
            } else {
                let margin = 10000;
                assert!(vault_account.lamports >= amount.lamports() - margin);
            }

            // assert vault has correct owner
            if let Version::Pinocchio = context.version {
                assert_eq!(&vault_account.data[0..32], alice.pubkey().as_ref());
            }
        }

        context.report();
    }
}

pub struct TestTopUp;

impl TestCase for TestTopUp {
    const LABEL: &str = "top up";

    fn run(mut context: Context) {
        let amount = lamports(100_000_000);
        let alice = context.initialized_account();

        let vault = deposit_to_vault(&mut context, &alice, amount);
        let _ = deposit_to_vault(&mut context, &alice, amount);

        {
            let vault_account = context.svm.get_account(&vault).unwrap();

            if let Version::Pinocchio = context.version {
                assert!(vault_account.lamports == amount.lamports() * 2);
            } else {
                let margin = 10000;
                assert!(vault_account.lamports >= amount.lamports() * 2 - margin);
            }

            // assert vault still has correct owner
            if let Version::Pinocchio = context.version {
                assert_eq!(&vault_account.data[0..32], alice.pubkey().as_ref());
            }
        }

        context.report();
    }
}

pub struct TestSettlePayment;

impl TestCase for TestSettlePayment {
    const LABEL: &str = "settle payment";

    fn run(mut context: Context) {
        let amount = lamports(100_000_000);
        let settle = lamports(10_000_000);

        let alice = context.initialized_account();

        let vault = deposit_to_vault(&mut context, &alice, amount);

        for (tip, _) in &meta::TIP_ACCOUNTS {
            settle_payment(&mut context, settle, &alice, vault, *tip);

            let tip_account = context.svm.get_account(&tip).unwrap();

            assert_eq!(tip_account.lamports, settle.lamports())
        }

        // let tip_account_trust_me_bro = context.empty_account();

        // // Reject foreign tip accounts
        // assert!(context.settle(tip_account_trust_me_bro, 1, 1, settle.into()).is_err());
        // assert!(context.svm.get_account(&tip_account_trust_me_bro).is_none());

        context.report();
    }
}

// pub struct TestInitiateClosure;

// impl TestCase for TestInitiateClosure {
//     const LABEL: &str = "initiate closure";

//     fn run(_context: Context) {
//         todo!();
//     }
// }

mod tests {
    use geppetto::test::test_versions;

    use super::*;

    #[test]
    fn deposit() {
        test_versions::<TestDeposit>();
    }

    #[test]
    fn topup() {
        test_versions::<TestTopUp>();
    }

    #[test]
    fn settle() {
        test_versions::<TestSettlePayment>();
    }
}
