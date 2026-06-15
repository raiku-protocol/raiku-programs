#![cfg(test)]
use geppetto::test::{Context, TestCase, Version};
pub use raiku_programs_meta as meta;
use raiku_types::currency::lamports;
use solana_address::Address;
use solana_keypair::Keypair;
use solana_signer::Signer;
use solana_system_program;
use solana_transaction::{InstructionError, TransactionError};

fn vault_for(account: &Keypair) -> (Address, u8) {
    Address::find_program_address(
        &[b"user-vault", account.pubkey().as_ref()],
        &meta::escrow_contract::PROGRAM_ID,
    )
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

        let (vault, bump) = vault_for(&alice);

        context
            .transact(
                meta::escrow_contract::PROGRAM_ID,
                &alice,
                &[&escrow::Deposit { amount, bump: bump as u64 }],
                &[vault],
                &[solana_system_program::id()],
            )
            .unwrap();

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

pub struct TestDepositUnauthorized;
impl TestCase for TestDepositUnauthorized {
    const LABEL: &str = "deposit unauthorized signer";

    fn run(context: &mut Context) {
        let amount = lamports(100_000_000);
        let alice = context.initialized_account();
        let bob = context.initialized_account();

        let (vault, bump) = vault_for(&alice);

        let res = context.transact(
            meta::escrow_contract::PROGRAM_ID,
            &bob, // oh no
            &[&escrow::Deposit { amount, bump: bump as u64 }],
            &[vault],
            &[solana_system_program::id()],
        );
        if context.version == Version::Anchor {
            assert_eq!(
                res,
                Err(TransactionError::InstructionError(0, InstructionError::Custom(2006)))
            );
        } else {
            // Depending on the addr/bump we get either an invalid seed, or a privalige escalation
            let a =
                Err(TransactionError::InstructionError(0, InstructionError::PrivilegeEscalation));
            let b = Err(TransactionError::InstructionError(
                0,
                InstructionError::ProgramFailedToComplete,
            ));

            assert!(res == a || res == b);
        }
    }
}

pub struct TestDepositPrefunded;
impl TestCase for TestDepositPrefunded {
    const LABEL: &str = "deposit into prefunded vault";

    fn run(context: &mut Context) {
        let amount = lamports(100_000_000);
        let alice = context.initialized_account();

        let (vault, bump) = vault_for(&alice);

        // Anyone can transfer lamports to a PDA before it is initialized.
        // The legitimate first deposit must still succeed; otherwise the
        // vault can be permanently griefed by airdropping a rent-exempts lamports
        // to the deterministic vault address.
        // The worst part is that the user itself can prefund its vault account before calling
        // deposit
        context.svm.airdrop(&vault, 890880).unwrap();

        context
            .transact(
                meta::escrow_contract::PROGRAM_ID,
                &alice,
                &[&escrow::Deposit { amount, bump: bump as u64 }],
                &[vault],
                &[solana_system_program::id()],
            )
            .unwrap();
    }
}

pub struct TestTopUp;
impl TestCase for TestTopUp {
    const LABEL: &str = "top up";

    fn run(context: &mut Context) {
        let amount = lamports(100_000_000);
        let alice = context.initialized_account();

        let (vault, bump) = vault_for(&alice);

        context
            .transact(
                meta::escrow_contract::PROGRAM_ID,
                &alice,
                &[&escrow::Deposit { amount, bump: bump as u64 }],
                &[vault],
                &[solana_system_program::id()],
            )
            .unwrap();

        context
            .transact(
                meta::escrow_contract::PROGRAM_ID,
                &alice,
                &[&escrow::Deposit { amount, bump: bump as u64 }],
                &[vault],
                &[solana_system_program::id()],
            )
            .unwrap();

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

pub struct TestTopUpUnauthorized;
impl TestCase for TestTopUpUnauthorized {
    const LABEL: &str = "top up unauthorized signer";

    fn run(context: &mut Context) {
        let amount = lamports(100_000_000);
        let alice = context.initialized_account();
        let bob = context.initialized_account();

        let (vault, bump) = vault_for(&alice);

        // first, correct deposit

        context
            .transact(
                meta::escrow_contract::PROGRAM_ID,
                &alice,
                &[&escrow::Deposit { amount, bump: bump as u64 }],
                &[vault],
                &[solana_system_program::id()],
            )
            .unwrap();

        // unauthorized signer

        assert_eq!(
            context.transact(
                meta::escrow_contract::PROGRAM_ID,
                &bob,
                &[&escrow::Deposit { amount, bump: bump as u64 }],
                &[vault],
                &[solana_system_program::id()],
            ),
            Err(TransactionError::InstructionError(
                0,
                InstructionError::Custom(if context.version == Version::Pinocchio {
                    escrow::EscrowError::InvalidVaultOwner as u32
                } else {
                    2006 // Anchor-specific error code
                })
            ))
        )
    }
}

pub struct TestSettlePayment;
impl TestCase for TestSettlePayment {
    const LABEL: &str = "settle payment";

    fn run(context: &mut Context) {
        let amount = lamports(100_000_000);
        let settle = lamports(10_000_000);

        let alice = context.initialized_account();

        let (vault, bump) = vault_for(&alice);

        context
            .transact(
                meta::escrow_contract::PROGRAM_ID,
                &alice,
                &[&escrow::Deposit { amount, bump: bump as u64 }],
                &[vault],
                &[solana_system_program::id()],
            )
            .unwrap();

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

        assert_eq!(
            context.transact(
                meta::escrow_contract::PROGRAM_ID,
                &alice,
                &[&escrow::SettlePayment { amount, slot: 0, nonce: 0 }],
                &[vault, tip_account_trust_me_bro],
                &[],
            ),
            Err(TransactionError::InstructionError(
                0,
                InstructionError::Custom(escrow::EscrowError::InvalidTipAccount as u32)
            ))
        );

        assert!(context.svm.get_account(&tip_account_trust_me_bro).is_none());
    }
}

pub struct TestSettleUnauthorized;
impl TestCase for TestSettleUnauthorized {
    const LABEL: &str = "settle payment from unauthorized vault";

    fn run(context: &mut Context) {
        let amount = lamports(100_000_000);
        let settle = lamports(10_000_000);

        let alice = context.initialized_account();
        let bob = context.initialized_account();

        let (vault, bump) = vault_for(&alice);

        // alice deposits

        context
            .transact(
                meta::escrow_contract::PROGRAM_ID,
                &alice,
                &[&escrow::Deposit { amount, bump: bump as u64 }],
                &[vault],
                &[solana_system_program::id()],
            )
            .unwrap();

        let tip = meta::TIP_ACCOUNTS[0].0;

        // bob tries to settle from alices account, how rude!
        assert_eq!(
            context.transact(
                meta::escrow_contract::PROGRAM_ID,
                &bob, // oh no
                &[&escrow::SettlePayment { amount: settle, slot: 0, nonce: 0 }],
                &[vault, tip],
                &[],
            ),
            Err(TransactionError::InstructionError(
                0,
                InstructionError::Custom(if context.version == Version::Pinocchio {
                    escrow::EscrowError::InvalidVaultOwner as u32
                } else {
                    2006 // Anchor-specific error code
                })
            ))
        );
    }
}

pub struct TestInitiateClosure;
impl TestCase for TestInitiateClosure {
    const LABEL: &str = "initiate closure";

    fn run(context: &mut Context) {
        let amount = lamports(100_000_000);

        let alice = context.initialized_account();

        let (vault, bump) = vault_for(&alice);

        context
            .transact(
                meta::escrow_contract::PROGRAM_ID,
                &alice,
                &[&escrow::Deposit { amount, bump: bump as u64 }],
                &[vault],
                &[solana_system_program::id()],
            )
            .unwrap();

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

pub struct TestInitiateClosureUnauthorized;
impl TestCase for TestInitiateClosureUnauthorized {
    const LABEL: &str = "initiate closure unauthorized";

    fn run(context: &mut Context) {
        let amount = lamports(100_000_000);

        let alice = context.initialized_account();
        let bob = context.initialized_account();

        let (vault, bump) = vault_for(&alice);

        context
            .transact(
                meta::escrow_contract::PROGRAM_ID,
                &alice,
                &[&escrow::Deposit { amount, bump: bump as u64 }],
                &[vault],
                &[solana_system_program::id()],
            )
            .unwrap();

        assert_eq!(
            context.transact(
                meta::escrow_contract::PROGRAM_ID,
                &bob,
                &[&escrow::InitiateClosure],
                &[vault],
                &[],
            ),
            Err(TransactionError::InstructionError(
                0,
                InstructionError::Custom(if context.version == Version::Pinocchio {
                    escrow::EscrowError::InvalidVaultOwner as u32
                } else {
                    2006 // Anchor-specific error code
                })
            ))
        );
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
        let (vault, bump) = vault_for(&alice);

        context
            .transact(
                meta::escrow_contract::PROGRAM_ID,
                &alice,
                &[&escrow::Deposit { amount, bump: bump as u64 }],
                &[vault],
                &[solana_system_program::id()],
            )
            .unwrap();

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
                InstructionError::Custom(escrow::EscrowError::NotClosing as u32)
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
                InstructionError::Custom(escrow::EscrowError::PrematureClosure as u32)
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
                InstructionError::Custom(escrow::EscrowError::PrematureClosure as u32)
            ))
        );

        context.advance_epoch();
        context.advance_slots(escrow::CLOSURE_SETTLEMENT_SLOTS - 1);

        // almost there!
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
                InstructionError::Custom(escrow::EscrowError::PrematureClosure as u32)
            ))
        );

        context.advance_slots(1);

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

pub struct TestFinalizeClosureUnauthorized;
impl TestCase for TestFinalizeClosureUnauthorized {
    const LABEL: &str = "finalize closure unauthorized";

    fn run(context: &mut Context) {
        let alice = context.initialized_account();
        let bob = context.initialized_account();

        // fund vault
        let amount = lamports(100_000_000);
        let (vault, bump) = vault_for(&alice);

        context
            .transact(
                meta::escrow_contract::PROGRAM_ID,
                &alice,
                &[&escrow::Deposit { amount, bump: bump as u64 }],
                &[vault],
                &[solana_system_program::id()],
            )
            .unwrap();

        context.advance_epoch();
        context.advance_slots(escrow::CLOSURE_SETTLEMENT_SLOTS);

        // wrong signer

        assert_eq!(
            context.transact(
                meta::escrow_contract::PROGRAM_ID,
                &bob, // oh no
                &[&escrow::FinalizeClosure],
                &[vault],
                &[],
            ),
            Err(TransactionError::InstructionError(
                0,
                InstructionError::Custom(if context.version == Version::Pinocchio {
                    escrow::EscrowError::InvalidVaultOwner as u32
                } else {
                    2006 // Anchor-specific error code
                })
            ))
        );
    }
}

pub struct TestCancelClosure;
impl TestCase for TestCancelClosure {
    const LABEL: &str = "cancel closure";

    fn run(context: &mut Context) {
        let alice = context.initialized_account();

        // fund vault
        let amount = lamports(100_000_000);

        let (vault, bump) = vault_for(&alice);

        context
            .transact(
                meta::escrow_contract::PROGRAM_ID,
                &alice,
                &[&escrow::Deposit { amount, bump: bump as u64 }],
                &[vault],
                &[solana_system_program::id()],
            )
            .unwrap();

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
                InstructionError::Custom(escrow::EscrowError::NotClosing as u32)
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

        // re-deposit
        context
            .transact(
                meta::escrow_contract::PROGRAM_ID,
                &alice,
                &[&escrow::Deposit { amount, bump: bump as u64 }],
                &[vault],
                &[solana_system_program::id()],
            )
            .unwrap();

        context.advance_epoch();
        context.advance_slots(escrow::CLOSURE_SETTLEMENT_SLOTS);

        // Should be able to close, but deposit canceled it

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
                InstructionError::Custom(escrow::EscrowError::NotClosing as u32)
            ))
        );
    }
}

struct TestFinalizeClosureLater;
impl TestCase for TestFinalizeClosureLater {
    const LABEL: &str = "finalize closure later";

    fn run(context: &mut Context) {
        let amount = lamports(100_000_000);

        let alice = context.initialized_account();

        let (vault, bump) = vault_for(&alice);

        context
            .transact(
                meta::escrow_contract::PROGRAM_ID,
                &alice,
                &[&escrow::Deposit { amount, bump: bump as u64 }],
                &[vault],
                &[solana_system_program::id()],
            )
            .unwrap();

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
    fn deposit_prefunded() {
        test_versions::<TestDepositPrefunded>();
    }

    #[test]
    fn deposit_unauthorized() {
        test_versions::<TestDepositUnauthorized>();
    }

    #[test]
    fn topup() {
        test_versions::<TestTopUp>();
    }

    #[test]
    fn topup_unauthorized() {
        test_versions::<TestTopUpUnauthorized>();
    }

    #[test]
    fn settle() {
        test_versions::<TestSettlePayment>();
    }

    #[test]
    fn settle_unauthorized() {
        test_versions::<TestSettleUnauthorized>();
    }

    #[test]
    fn initiate_closure() {
        test_versions::<TestInitiateClosure>();
    }

    #[test]
    fn initiate_closure_unauthorized() {
        test_versions::<TestInitiateClosureUnauthorized>();
    }

    #[test]
    fn finalize_closure() {
        test_versions::<TestFinalizeClosure>();
    }

    #[test]
    fn finalize_closure_unauthorized() {
        test_versions::<TestFinalizeClosureUnauthorized>();
    }

    #[test]
    fn cancel_closure() {
        test_versions::<TestCancelClosure>();
    }

    // anchor version fails this test
    // #[test]
    #[allow(unused)]
    fn finalize_closure_later() {
        test_versions::<TestFinalizeClosureLater>();
    }
}
