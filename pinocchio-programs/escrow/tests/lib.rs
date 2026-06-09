#![cfg(test)]
use geppetto::test::{Context, TestCase, Version};
pub use raiku_programs_meta as meta;
use raiku_types::currency::{lamports, Lamports};
use solana_address::Address;
use solana_clock::Clock;
use solana_keypair::Keypair;
use solana_signer::Signer;
use solana_system_program;

fn deposit_to_vault(context: &mut Context, account: &Keypair, amount: Lamports) -> Address {
    let (vault, vault_bump) = Address::find_program_address(
        &[b"user-vault", account.pubkey().as_ref()],
        &meta::escrow_contract::PROGRAM_ID,
    );

    context
        .transact(
            meta::escrow_contract::PROGRAM_ID,
            account,
            &[&escrow::Deposit { amount, bump: vault_bump as u64 }],
            &[vault],
            &[solana_system_program::id()],
        )
        .unwrap();

    vault
}

// fn settle_payment(
//     context: &mut Context,
//     amount: Lamports,
//     user: &Keypair,
//     vault: Address,
//     tip_account: Address,
// ) -> Result<(), ()> {
//     let tx = Transaction::new_signed_with_payer(
//         &[escrow::SettlePayment { amount, slot: 0, nonce: 0 }.as_instruction(
//             meta::escrow_contract::PROGRAM_ID,
//             vec![
//                 AccountMeta::new(user.pubkey(), true),
//                 AccountMeta::new(vault, false),
//                 AccountMeta::new(tip_account, false),
//                 AccountMeta::new_readonly(solana_system_program::id(), false),
//             ],
//         )],
//         Some(&user.pubkey()),
//         &[&user],
//         context.svm.latest_blockhash(),
//     );

//     context.transact(tx)
// }

pub struct TestDeposit;

impl TestCase for TestDeposit {
    const LABEL: &str = "deposit";

    fn run(context: &mut Context) {
        let amount = lamports(100_000_000);
        let alice = context.initialized_account();

        {
            let ac = context.svm.get_account(&alice.pubkey()).unwrap();
            assert_eq!(ac.lamports, Context::AIRDROP.lamports());
        }

        let vault = deposit_to_vault(context, &alice, amount);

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
    }
}

pub struct TestTopUp;

impl TestCase for TestTopUp {
    const LABEL: &str = "top up";

    fn run(context: &mut Context) {
        let amount = lamports(100_000_000);
        let alice = context.initialized_account();

        let vault = deposit_to_vault(context, &alice, amount);
        let _ = deposit_to_vault(context, &alice, amount);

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
    }
}

pub struct TestSettlePayment;

impl TestCase for TestSettlePayment {
    const LABEL: &str = "settle payment";

    fn run(context: &mut Context) {
        let amount = lamports(100_000_000);
        let settle = lamports(10_000_000);

        let alice = context.initialized_account();

        let vault = deposit_to_vault(context, &alice, amount);

        for (tip, _) in meta::TIP_ACCOUNTS {
            context
                .transact(
                    meta::escrow_contract::PROGRAM_ID,
                    &alice,
                    &[&escrow::SettlePayment { amount: settle, slot: 0, nonce: 0 }],
                    &[vault, tip],
                    &[],
                )
                .unwrap();

            let tip_account = context.svm.get_account(&tip).unwrap();

            assert_eq!(tip_account.lamports, settle.lamports())
        }

        let tip_account_trust_me_bro = context.empty_account().pubkey();

        let illegal = context.transact(
            meta::escrow_contract::PROGRAM_ID,
            &alice,
            &[&escrow::SettlePayment { amount, slot: 0, nonce: 0 }],
            &[vault, tip_account_trust_me_bro],
            &[],
        );

        assert!(illegal.is_err());
        assert!(context.svm.get_account(&tip_account_trust_me_bro).is_none());
    }
}

pub struct TestInitiateClosure;

impl TestCase for TestInitiateClosure {
    const LABEL: &str = "initiate closure";

    fn run(context: &mut Context) {
        let amount = lamports(100_000_000);

        let alice = context.initialized_account();

        let vault = deposit_to_vault(context, &alice, amount);

        // let initial_balance = context.svm.get_account(&vault).unwrap().lamports;
        let _current_epoch = context.svm.get_sysvar::<Clock>().epoch;

        context
            .transact(
                meta::escrow_contract::PROGRAM_ID,
                &alice,
                &[&escrow::InitiateClosure],
                &[vault],
                &[],
            )
            .unwrap();
    }
}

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

    // #[test]
    // fn initiate_closure() {
    //     test_versions::<TestInitiateClosure>();
    // }
}
