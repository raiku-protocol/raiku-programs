#![cfg(test)]
use geppetto::test::{Context, TestCase, Version};
pub use raiku_programs_meta as meta;
use raiku_types::currency::lamports;
use solana_address::Address;
use solana_keypair::Keypair;
use solana_signer::Signer;
use solana_system_program;
use solana_transaction::{InstructionError, TransactionError};

fn vault_for(account: &Keypair, v: Version) -> (Address, u8) {
    Address::find_program_address(&[b"user-vault", account.pubkey().as_ref()], &v.id())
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

        let (vault, bump) = vault_for(&alice, context.version);

        context
            .transact(
                context.version.id(),
                &alice,
                &[&alice],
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

            assert_eq!(&vault_account.data[8..40], alice.pubkey().as_ref());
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

        let (vault, bump) = vault_for(&alice, context.version);

        let res = context.transact(
            context.version.id(),
            &bob,
            &[&bob], // oh no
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

        let (vault, bump) = vault_for(&alice, context.version);

        // Anyone can transfer lamports to a PDA before it is initialized.
        // The legitimate first deposit must still succeed; otherwise the
        // vault can be permanently griefed by airdropping a rent-exempts lamports
        // to the deterministic vault address.
        // The worst part is that the user itself can prefund its vault account before calling
        // deposit
        context.svm.airdrop(&vault, 890880).unwrap();

        context
            .transact(
                context.version.id(),
                &alice,
                &[&alice],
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

        let (vault, bump) = vault_for(&alice, context.version);

        context
            .transact(
                context.version.id(),
                &alice,
                &[&alice],
                &[&escrow::Deposit { amount, bump: bump as u64 }],
                &[vault],
                &[solana_system_program::id()],
            )
            .unwrap();

        context
            .transact(
                context.version.id(),
                &alice,
                &[&alice],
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
            assert_eq!(&vault_account.data[8..40], alice.pubkey().as_ref());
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

        let (vault, bump) = vault_for(&alice, context.version);

        // first, correct deposit

        context
            .transact(
                context.version.id(),
                &alice,
                &[&alice],
                &[&escrow::Deposit { amount, bump: bump as u64 }],
                &[vault],
                &[solana_system_program::id()],
            )
            .unwrap();

        // unauthorized signer

        assert_eq!(
            context.transact(
                context.version.id(),
                &bob,
                &[&bob],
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

/// The v2 (Anchor) `settle_payment` wire shape: no fee, no marketplace
/// signer. The deployed v2 program keeps this layout; only the v3
/// (pinocchio) program supports the paymaster shape.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Zeroable, bytemuck::Pod)]
struct LegacySettlePayment {
    slot: u64,
    nonce: u64,
    amount: raiku_types::currency::Lamports,
}

impl geppetto::Instruction for LegacySettlePayment {
    fn discriminator(&self) -> [u8; 8] {
        meta::escrow_contract::instructions::settle_payment::DISCRIMINATOR
    }

    fn invoke(
        self,
        _program_id: &Address,
        _accounts: &mut [pinocchio::AccountView],
    ) -> pinocchio::ProgramResult {
        unreachable!("client-side test builder only")
    }
}

pub struct TestSettlePayment;
impl TestCase for TestSettlePayment {
    const LABEL: &str = "settle payment";

    fn run(context: &mut Context) {
        let amount = lamports(100_000_000);
        let settle = lamports(10_000_000);

        let alice = context.initialized_account();

        let (vault, bump) = vault_for(&alice, context.version);

        context
            .transact(
                context.version.id(),
                &alice,
                &[&alice],
                &[&escrow::Deposit { amount, bump: bump as u64 }],
                &[vault],
                &[solana_system_program::id()],
            )
            .unwrap();

        match context.version {
            // v2: the user is sole signer and fee payer, 3 accounts, 24-byte data.
            Version::Anchor => {
                for (tip, _) in meta::TIP_ACCOUNTS {
                    context
                        .transact(
                            context.version.id(),
                            &alice,
                            &[&alice],
                            &[&LegacySettlePayment { amount: settle, slot: 0, nonce: 0 }],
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
                        context.version.id(),
                        &alice,
                        &[&alice],
                        &[&LegacySettlePayment { amount, slot: 0, nonce: 0 }],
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
            // v3: the marketplace co-signs as fee payer and is reimbursed from the vault.
            Version::Pinocchio => {
                // 2 signatures (user + marketplace) x 5_000 base fee: the vault
                // reimburses exactly what the marketplace pays as tx fee payer.
                let fee = lamports(10_000);

                let marketplace = context.initialized_account();

                let alice_initial = context.svm.get_account(&alice.pubkey()).unwrap().lamports;
                let marketplace_initial =
                    context.svm.get_account(&marketplace.pubkey()).unwrap().lamports;
                let vault_initial = context.svm.get_account(&vault).unwrap().lamports;

                for (tip, _) in meta::TIP_ACCOUNTS {
                    context
                        .transact(
                            context.version.id(),
                            &marketplace,
                            &[&alice, &marketplace],
                            &[&escrow::SettlePayment { amount: settle, slot: 0, nonce: 0, fee }],
                            &[vault, tip],
                            &[],
                        )
                        .unwrap();

                    let tip_account = context.svm.get_account(&tip).unwrap();

                    assert_eq!(tip_account.lamports, settle.lamports())
                }

                // The bidder's wallet is never debited: the marketplace pays the tx
                // fee and the vault reimburses it, so the marketplace nets zero.
                let alice_final = context.svm.get_account(&alice.pubkey()).unwrap().lamports;
                assert_eq!(alice_final, alice_initial);

                let marketplace_final =
                    context.svm.get_account(&marketplace.pubkey()).unwrap().lamports;
                assert_eq!(marketplace_final, marketplace_initial);

                let vault_final = context.svm.get_account(&vault).unwrap().lamports;
                assert_eq!(
                    vault_final,
                    vault_initial -
                        (settle.lamports() + fee.lamports()) * (meta::TIP_ACCOUNTS.len() as u64)
                );

                let tip_account_trust_me_bro = context.empty_account().pubkey();

                assert_eq!(
                    context.transact(
                        context.version.id(),
                        &marketplace,
                        &[&alice, &marketplace],
                        &[&escrow::SettlePayment { amount, slot: 0, nonce: 0, fee }],
                        &[vault, tip_account_trust_me_bro],
                        &[],
                    ),
                    Err(TransactionError::InstructionError(
                        0,
                        InstructionError::Custom(escrow::EscrowError::InvalidTipAccount as u32)
                    ))
                );

                assert!(context.svm.get_account(&tip_account_trust_me_bro).is_none());

                let tip = meta::TIP_ACCOUNTS[0].0;

                // legacy 3-account shape is rejected
                assert_eq!(
                    context.transact(
                        context.version.id(),
                        &alice,
                        &[&alice],
                        &[&escrow::SettlePayment { amount: settle, slot: 0, nonce: 0, fee }],
                        &[vault, tip],
                        &[],
                    ),
                    Err(TransactionError::InstructionError(
                        0,
                        InstructionError::NotEnoughAccountKeys
                    ))
                );

                // marketplace present but not signing
                assert_eq!(
                    context.transact(
                        context.version.id(),
                        &alice,
                        &[&alice],
                        &[&escrow::SettlePayment { amount: settle, slot: 0, nonce: 0, fee }],
                        &[vault, tip, marketplace.pubkey()],
                        &[],
                    ),
                    Err(TransactionError::InstructionError(
                        0,
                        InstructionError::MissingRequiredSignature
                    ))
                );
            }
        }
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

        let (vault, bump) = vault_for(&alice, context.version);

        // alice deposits

        context
            .transact(
                context.version.id(),
                &alice,
                &[&alice],
                &[&escrow::Deposit { amount, bump: bump as u64 }],
                &[vault],
                &[solana_system_program::id()],
            )
            .unwrap();

        let tip = meta::TIP_ACCOUNTS[0].0;

        // bob tries to settle from alices account, how rude!
        let result = match context.version {
            Version::Anchor => context.transact(
                context.version.id(),
                &bob,
                &[&bob], // oh no
                &[&LegacySettlePayment { amount: settle, slot: 0, nonce: 0 }],
                &[vault, tip],
                &[],
            ),
            Version::Pinocchio => {
                let fee = lamports(10_000);
                let marketplace = context.initialized_account();
                context.transact(
                    context.version.id(),
                    &marketplace,
                    &[&bob, &marketplace], // oh no
                    &[&escrow::SettlePayment { amount: settle, slot: 0, nonce: 0, fee }],
                    &[vault, tip],
                    &[],
                )
            }
        };

        assert_eq!(
            result,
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

        let (vault, bump) = vault_for(&alice, context.version);

        context
            .transact(
                context.version.id(),
                &alice,
                &[&alice],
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
                context.version.id(),
                &alice,
                &[&alice],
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

        let (vault, bump) = vault_for(&alice, context.version);

        context
            .transact(
                context.version.id(),
                &alice,
                &[&alice],
                &[&escrow::Deposit { amount, bump: bump as u64 }],
                &[vault],
                &[solana_system_program::id()],
            )
            .unwrap();

        assert_eq!(
            context.transact(
                context.version.id(),
                &bob,
                &[&bob],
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
        let (vault, bump) = vault_for(&alice, context.version);

        context
            .transact(
                context.version.id(),
                &alice,
                &[&alice],
                &[&escrow::Deposit { amount, bump: bump as u64 }],
                &[vault],
                &[solana_system_program::id()],
            )
            .unwrap();

        // Finalize without initiating
        assert_eq!(
            context.transact(
                context.version.id(),
                &alice,
                &[&alice],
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
                context.version.id(),
                &alice,
                &[&alice],
                &[&escrow::InitiateClosure],
                &[vault],
                &[],
            )
            .unwrap();

        // Finalize without waiting
        assert_eq!(
            context.transact(
                context.version.id(),
                &alice,
                &[&alice],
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

        // Finalize too early in next epoch
        assert_eq!(
            context.transact(
                context.version.id(),
                &alice,
                &[&alice],
                &[&escrow::FinalizeClosure],
                &[vault],
                &[],
            ),
            Err(TransactionError::InstructionError(
                0,
                InstructionError::Custom(escrow::EscrowError::PrematureClosure as u32)
            ))
        );

        context.advance_slots(escrow::CLOSURE_SETTLEMENT_SLOTS - 1);

        // almost there!
        assert_eq!(
            context.transact(
                context.version.id(),
                &alice,
                &[&alice],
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
                context.version.id(),
                &alice,
                &[&alice],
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
        let (vault, bump) = vault_for(&alice, context.version);

        context
            .transact(
                context.version.id(),
                &alice,
                &[&alice],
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
                context.version.id(),
                &bob,
                &[&bob], // oh no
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

        let (vault, bump) = vault_for(&alice, context.version);

        context
            .transact(
                context.version.id(),
                &alice,
                &[&alice],
                &[&escrow::Deposit { amount, bump: bump as u64 }],
                &[vault],
                &[solana_system_program::id()],
            )
            .unwrap();

        // Finalize without initiating
        assert_eq!(
            context.transact(
                context.version.id(),
                &alice,
                &[&alice],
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
                context.version.id(),
                &alice,
                &[&alice],
                &[&escrow::InitiateClosure],
                &[vault],
                &[],
            )
            .unwrap();

        // re-deposit
        context
            .transact(
                context.version.id(),
                &alice,
                &[&alice],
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
                context.version.id(),
                &alice,
                &[&alice],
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

        let (vault, bump) = vault_for(&alice, context.version);

        context
            .transact(
                context.version.id(),
                &alice,
                &[&alice],
                &[&escrow::Deposit { amount, bump: bump as u64 }],
                &[vault],
                &[solana_system_program::id()],
            )
            .unwrap();

        // Initiate closure
        context
            .transact(
                context.version.id(),
                &alice,
                &[&alice],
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
                context.version.id(),
                &alice,
                &[&alice],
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
