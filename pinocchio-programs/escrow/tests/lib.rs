#![cfg(test)]
#![cfg(feature = "testing")]
use geppetto::{
    test::{Context, TestCase, Version},
    InstructionExt,
};
pub use raiku_programs_meta as meta;
use raiku_types::currency::lamports;
use solana_address::Address;
use solana_signer::Signer;
use solana_system_program;
use solana_transaction::{AccountMeta, Transaction};

pub struct TestDeposit;

impl TestCase for TestDeposit {
    const LABEL: &str = "deposit";

    fn run(mut context: Context) {
        let deposit = lamports(100_000_000);

        let alice = context.initialized_account();

        {
            let ac = context.svm.get_account(&alice.pubkey()).unwrap();
            assert_eq!(ac.lamports, Context::AIRDROP.lamports());
        }

        let (vault, vault_bump) = Address::find_program_address(
            &[b"user-vault", alice.pubkey().as_ref()],
            &meta::escrow_contract::PROGRAM_ID,
        );

        let tx = Transaction::new_signed_with_payer(
            &[escrow::Deposit { amount: lamports(100_000_000), bump: vault_bump as u64 }
                .as_instruction(
                    meta::escrow_contract::PROGRAM_ID,
                    vec![
                        AccountMeta::new(alice.pubkey(), true),
                        AccountMeta::new(vault, false),
                        AccountMeta::new_readonly(solana_system_program::id(), false),
                    ],
                )],
            Some(&alice.pubkey()),
            &[&alice],
            context.svm.latest_blockhash(),
        );

        context.transact(tx).unwrap();

        {
            let vault_account = context.svm.get_account(&vault).unwrap();

            if let Version::Pinocchio = context.version {
                assert!(vault_account.lamports == deposit.lamports());
            } else {
                let margin = 10000;
                assert!(vault_account.lamports >= deposit.lamports() - margin);
            }

            // assert vault has correct owner
            if let Version::Pinocchio = context.version {
                assert_eq!(&vault_account.data[0..32], alice.pubkey().as_ref());
            }
        }

        context.report();
    }
}

// pub struct TestTopUp;

// impl TestCase for TestTopUp {
//     const LABEL: &str = "top up";

//     fn run(mut context: Context) {
//         let deposit = lamports(100_000_000);

//         context.deposit(deposit).unwrap();
//         context.deposit(deposit).unwrap();

//         {
//             let vault_account = context.svm.get_account(&context.vault).unwrap();

//             if let Version::Pinocchio = context.version {
//                 assert!(vault_account.lamports == deposit.lamports() * 2);
//             } else {
//                 let margin = 10000;
//                 assert!(vault_account.lamports >= deposit.lamports() * 2 - margin);
//             }

//             // assert vault still has correct owner
//             if let Version::Pinocchio = context.version {
//                 assert_eq!(&vault_account.data[0..32], context.alice.pubkey().as_ref());
//             }
//         }

//         context.report();
//     }
// }

// pub struct TestSettlePayment;

// impl TestCase for TestSettlePayment {
//     const LABEL: &str = "settle payment";

//     fn run(mut context: Context) {
//         let deposit = lamports(100_000_000);
//         let settle = lamports(1_000_000);

//         context.deposit(deposit).unwrap();

//         for (tip, _) in &meta::TIP_ACCOUNTS {
//             context.settle(*tip, 1, 1, settle.into()).unwrap();

//             let tip_account = context.svm.get_account(&tip).unwrap();

//             assert_eq!(tip_account.lamports, settle.lamports())
//         }

//         // Reject foreign tip accounts
//         assert!(context.settle(context.tip_account_trust_me_bro, 1, 1, settle.into()).is_err());
//         assert!(context.svm.get_account(&context.tip_account_trust_me_bro).is_none());

//         context.report();
//     }
// }

// pub struct TestInitiateClosure;

// impl TestCase for TestInitiateClosure {
//     const LABEL: &str = "initiate closure";

//     fn run(_context: Context) {
//         todo!();
//     }
// }
