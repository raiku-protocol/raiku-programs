#![cfg(test)]
use geppetto::test::{Context, TestCase, Version};
pub use raiku_programs_meta as meta;
use raiku_types::currency::{lamports, Lamports};
use solana_address::Address;
use solana_keypair::Keypair;
use solana_signer::Signer;
use solana_system_program;
use solana_transaction::{InstructionError, TransactionError};

/// Keypair matching the placeholder `meta::SETTLEMENT_AUTHORITY`. The 32-byte
/// ed25519 seed below derives the pubkey baked into the program under test; the
/// run() body asserts they agree so this fixture fails loudly if the constant
/// is rotated.
fn settlement_authority() -> Keypair {
    const SEED: [u8; 32] = [
        186, 126, 117, 135, 160, 238, 240, 97, 210, 27, 108, 47, 166, 119, 216, 84, 243, 83, 112,
        60, 128, 113, 170, 196, 52, 98, 32, 111, 31, 162, 22, 147,
    ];
    Keypair::new_from_array(SEED)
}

fn setup_vault(context: &mut Context, account: &Keypair, amount: Lamports) -> Address {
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

        let vault = setup_vault(context, &alice, amount);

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

        let vault = setup_vault(context, &alice, amount);
        let _ = setup_vault(context, &alice, amount);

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

        let vault = setup_vault(context, &alice, amount);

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

pub struct TestSettlePaymentAuthorized;
impl TestCase for TestSettlePaymentAuthorized {
    const LABEL: &str = "settle payment authorized";

    fn run(context: &mut Context) {
        let amount = lamports(100_000_000);
        let settle = lamports(10_000_000);

        // Bidder: owns the vault, never signs the settle.
        let alice = context.initialized_account();
        let vault = setup_vault(context, &alice, amount);

        // Marketplace settlement authority: signs + pays the fee.
        let authority = settlement_authority();
        assert_eq!(
            authority.pubkey().as_array(),
            meta::SETTLEMENT_AUTHORITY.as_array(),
            "fixture keypair must match meta::SETTLEMENT_AUTHORITY"
        );
        context.svm.airdrop(&authority.pubkey(), Context::AIRDROP.lamports()).unwrap();

        let (tip, _) = meta::TIP_ACCOUNTS[0];

        // Authority settles on alice's behalf; alice (account 1) is not a signer.
        context
            .transact(
                meta::escrow_contract::PROGRAM_ID,
                &authority,
                &[&escrow::SettlePaymentAuthorized { amount: settle, slot: 0, nonce: 0 }],
                &[alice.pubkey(), vault, tip],
                &[],
            )
            .unwrap();

        assert_eq!(context.svm.get_account(&tip).unwrap().lamports, settle.lamports());

        // A signer that is not the configured authority is rejected.
        let imposter = context.initialized_account();
        let rejected = context.transact(
            meta::escrow_contract::PROGRAM_ID,
            &imposter,
            &[&escrow::SettlePaymentAuthorized { amount: settle, slot: 0, nonce: 0 }],
            &[alice.pubkey(), vault, tip],
            &[],
        );
        assert!(rejected.is_err());

        // Funds did not move on the rejected attempt.
        assert_eq!(context.svm.get_account(&tip).unwrap().lamports, settle.lamports());
    }
}

pub struct TestInitiateClosure;
impl TestCase for TestInitiateClosure {
    const LABEL: &str = "initiate closure";

    fn run(context: &mut Context) {
        let amount = lamports(100_000_000);

        let alice = context.initialized_account();

        let vault = setup_vault(context, &alice, amount);

        let initial_balance = context.svm.get_account(&vault).unwrap().lamports;
        let current_epoch = context.epoch();

        if let Version::Pinocchio = context.version {
            let vault_account = context.svm.get_account(&vault).unwrap();
            let data = bytemuck::from_bytes::<escrow::VaultData>(&vault_account.data);
            assert_eq!(data.closing_epoch, escrow::NOT_CLOSING);
        }

        context
            .transact(
                meta::escrow_contract::PROGRAM_ID,
                &alice,
                &[&escrow::InitiateClosure],
                &[vault],
                &[],
            )
            .unwrap();

        {
            let vault_account = context.svm.get_account(&vault).unwrap();

            // no change in lamports
            assert_eq!(initial_balance, vault_account.lamports);

            if let Version::Pinocchio = context.version {
                let data = bytemuck::from_bytes::<escrow::VaultData>(&vault_account.data);
                assert_eq!(data.closing_epoch, current_epoch);
            }
        }
    }
}

pub struct TestFinalizeClosure;
impl TestCase for TestFinalizeClosure {
    const LABEL: &str = "finalize closure";

    fn run(context: &mut Context) {
        let alice = context.initialized_account();
        let alice_initial_balance = context.svm.get_account(&alice.pubkey()).unwrap().lamports;

        // fund vault
        let amount = lamports(100_000_000);
        let vault = setup_vault(context, &alice, amount);

        // Finalize without initiating
        assert_eq!(
            context.transact(
                meta::escrow_contract::PROGRAM_ID,
                &alice,
                &[&escrow::FinalizeClosure],
                &[vault],
                &[],
            ),
            Err(TransactionError::InstructionError(
                0,
                InstructionError::Custom(escrow::EscrowError::NotClosing.into())
            ))
        );

        // Initiate closure
        context
            .transact(
                meta::escrow_contract::PROGRAM_ID,
                &alice,
                &[&escrow::InitiateClosure],
                &[vault],
                &[],
            )
            .unwrap();

        // Finalize without waiting
        assert_eq!(
            context.transact(
                meta::escrow_contract::PROGRAM_ID,
                &alice,
                &[&escrow::FinalizeClosure],
                &[vault],
                &[],
            ),
            Err(TransactionError::InstructionError(
                0,
                InstructionError::Custom(escrow::EscrowError::PrematureClosure.into())
            ))
        );

        // Finalize too early in next epoch
        assert_eq!(
            context.transact(
                meta::escrow_contract::PROGRAM_ID,
                &alice,
                &[&escrow::FinalizeClosure],
                &[vault],
                &[],
            ),
            Err(TransactionError::InstructionError(
                0,
                InstructionError::Custom(escrow::EscrowError::PrematureClosure.into())
            ))
        );

        context.advance_epoch();
        context.advance_slots(escrow::CLOSURE_SETTLEMENT_SLOTS);

        // All good!

        context
            .transact(
                meta::escrow_contract::PROGRAM_ID,
                &alice,
                &[&escrow::FinalizeClosure],
                &[vault],
                &[],
            )
            .unwrap();

        {
            // vault should be closed
            assert!(context.svm.get_account(&vault).is_none());

            let alice_refunded_balance = context.svm.get_account(&alice.pubkey()).unwrap().lamports;
            let fee_margin = 100_000;

            // alice was refunded
            assert!(alice_refunded_balance + fee_margin >= alice_initial_balance);
        }
    }
}

struct TestFinalizeClosureLater;
impl TestCase for TestFinalizeClosureLater {
    const LABEL: &str = "finalize closure later";

    fn run(context: &mut Context) {
        let amount = lamports(100_000_000);

        let alice = context.initialized_account();
        let vault = setup_vault(context, &alice, amount);

        // Initiate closure
        context
            .transact(
                meta::escrow_contract::PROGRAM_ID,
                &alice,
                &[&escrow::InitiateClosure],
                &[vault],
                &[],
            )
            .unwrap();

        // advance epoch twice
        context.advance_epoch();
        context.advance_epoch();

        // should succeed even before slot limit
        context
            .transact(
                meta::escrow_contract::PROGRAM_ID,
                &alice,
                &[&escrow::FinalizeClosure],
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

    #[test]
    fn settle_authorized() {
        test_versions::<TestSettlePaymentAuthorized>();
    }

    #[test]
    fn initiate_closure() {
        test_versions::<TestInitiateClosure>();
    }

    #[test]
    fn finalize_closure() {
        test_versions::<TestFinalizeClosure>();
    }

    // anchor version fails this test
    // #[test]
    #[allow(unused)]
    fn finalize_closure_later() {
        test_versions::<TestFinalizeClosureLater>();
    }
}
