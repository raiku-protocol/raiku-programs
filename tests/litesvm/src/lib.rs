#[cfg(test)]
mod test {
    use litesvm::LiteSVM;
    pub use raiku_programs_meta as meta;
    use raiku_types::currency::{lamports, Lamports, MicroLamports};
    use solana_sdk::{
        instruction::{AccountMeta, Instruction},
        pubkey::Pubkey,
        signature::Keypair,
        signer::Signer,
        transaction::Transaction,
    };

    // extra printing
    const DEBUG: bool = false;

    #[derive(Clone, Copy, Debug)]
    enum Version {
        Anchor,
        Pinocchio,
    }

    impl Version {
        fn program(self) -> &'static str {
            match self {
                Self::Anchor => "../../target/deploy/escrow_contract.so",
                Self::Pinocchio => "../../target/sbpf-solana-solana/release/escrow.so",
            }
        }
    }

    struct ExtendedContext {
        svm: LiteSVM,
        alice: Keypair,
        vault: Pubkey,
        vault_bump: u8,
        // Tip account with 2x return on your SOL
        tip_account_trust_me_bro: Pubkey,
        version: Version,
        label: &'static str,
        cus_total: u64,
    }

    impl ExtendedContext {
        fn new(airdrop: Lamports, version: Version, label: &'static str) -> Self {
            let alice = Keypair::new();
            let tip_2x = Pubkey::new_unique();
            let (vault, vault_bump) = Pubkey::find_program_address(
                &[b"user-vault", alice.pubkey().as_ref()],
                &meta::escrow_contract::PROGRAM_ID,
            );

            let mut svm = LiteSVM::new();

            svm.add_program_from_file(meta::escrow_contract::PROGRAM_ID, version.program())
                .unwrap();
            svm.airdrop(&alice.pubkey(), airdrop.lamports()).unwrap();

            ExtendedContext {
                svm,
                alice,
                vault,
                vault_bump,
                tip_account_trust_me_bro: tip_2x,
                version,
                label,
                cus_total: 0,
            }
        }

        fn deposit(&mut self, amount: Lamports) -> Result<(), ()> {
            let mut bytes = Vec::from(meta::escrow_contract::instructions::deposit::DISCRIMINATOR);
            bytes.extend_from_slice(&amount.lamports().to_le_bytes());
            bytes.push(self.vault_bump);

            let tx = Transaction::new_signed_with_payer(
                &[Instruction::new_with_bytes(
                    meta::escrow_contract::PROGRAM_ID,
                    &bytes,
                    vec![
                        AccountMeta::new(self.alice.pubkey(), true),
                        AccountMeta::new(self.vault, false),
                        AccountMeta::new_readonly(solana_system_program::id(), false),
                    ],
                )],
                Some(&self.alice.pubkey()),
                &[&self.alice],
                self.svm.latest_blockhash(),
            );

            self.transact(tx)
        }

        fn settle(
            &mut self,
            tip_account: Pubkey,
            slot: u64,
            nonce: u64,
            amount: MicroLamports,
        ) -> Result<(), ()> {
            let mut bytes =
                Vec::from(meta::escrow_contract::instructions::settle_payment::DISCRIMINATOR);

            bytes.extend_from_slice(&slot.to_le_bytes());
            bytes.extend_from_slice(&nonce.to_le_bytes());

            let amount_lamports = amount.to_lamports_ceil().lamports();
            bytes.extend_from_slice(&amount_lamports.to_le_bytes());

            let tx = Transaction::new_signed_with_payer(
                &[Instruction::new_with_bytes(
                    meta::escrow_contract::PROGRAM_ID,
                    &bytes,
                    vec![
                        AccountMeta::new(self.alice.pubkey(), true),
                        AccountMeta::new(self.vault, false),
                        AccountMeta::new(tip_account, false),
                        AccountMeta::new_readonly(solana_system_program::id(), false),
                    ],
                )],
                Some(&self.alice.pubkey()),
                &[&self.alice],
                self.svm.latest_blockhash(),
            );

            self.transact(tx)
        }

        fn transact(&mut self, tx: Transaction) -> Result<(), ()> {
            match self.svm.send_transaction(tx) {
                Ok(meta) => {
                    if DEBUG {
                        println!(
                            "success, consumed {} cus\n  {}\n",
                            meta.compute_units_consumed,
                            meta.logs.join("\n  ")
                        );
                    }
                    self.cus_total += meta.compute_units_consumed;
                }
                Err(e) => {
                    if DEBUG {
                        println!("err:\n{e:#?}");
                    }
                    return Err(());
                }
            };
            self.svm.expire_blockhash();
            Ok(())
        }

        fn report(&self) {
            println!("{} {:?} - {} cus", self.label, self.version, self.cus_total)
        }
    }

    #[test]
    fn escrow_deposit_anchor() {
        escrow_deposit(Version::Anchor);
    }

    #[test]
    fn escrow_deposit_pinocchio() {
        escrow_deposit(Version::Pinocchio);
    }

    #[test]
    fn escrow_top_up_anchor() {
        escrow_top_up(Version::Anchor);
    }

    #[test]
    fn escrow_top_up_pinocchio() {
        escrow_top_up(Version::Pinocchio);
    }

    #[test]
    fn escrow_settle_payment_anchor() {
        escrow_settle_payment(Version::Anchor);
    }

    #[test]
    fn escrow_settle_payment_pinocchio() {
        escrow_settle_payment(Version::Pinocchio);
    }

    fn escrow_deposit(version: Version) {
        let airdrop = lamports(1_000_000_000);
        let deposit = lamports(100_000_000);

        let mut context = ExtendedContext::new(airdrop, version, "escrow deposit");

        {
            let ac = context.svm.get_account(&context.alice.pubkey()).unwrap();
            assert_eq!(ac.lamports, airdrop.lamports());
        }
        context.deposit(deposit).unwrap();

        {
            let vault_account = context.svm.get_account(&context.vault).unwrap();

            if let Version::Pinocchio = version {
                assert!(vault_account.lamports == deposit.lamports());
            } else {
                let margin = 10000;
                assert!(vault_account.lamports >= deposit.lamports() - margin);
            }

            // assert vault has correct owner
            if let Version::Pinocchio = version {
                assert_eq!(&vault_account.data[0..32], context.alice.pubkey().as_ref());
            }
        }

        context.report();
    }

    fn escrow_top_up(version: Version) {
        let airdrop = lamports(1_000_000_000);
        let deposit = lamports(100_000_000);

        let mut context = ExtendedContext::new(airdrop, version, "escrow top up");

        context.deposit(deposit).unwrap();
        context.deposit(deposit).unwrap();

        {
            let vault_account = context.svm.get_account(&context.vault).unwrap();

            if let Version::Pinocchio = version {
                assert!(vault_account.lamports == deposit.lamports() * 2);
            } else {
                let margin = 10000;
                assert!(vault_account.lamports >= deposit.lamports() * 2 - margin);
            }

            // assert vault still has correct owner
            if let Version::Pinocchio = version {
                assert_eq!(&vault_account.data[0..32], context.alice.pubkey().as_ref());
            }
        }

        context.report();
    }

    fn escrow_settle_payment(version: Version) {
        let airdrop = lamports(1_000_000_000);
        let deposit = lamports(100_000_000);
        let settle = lamports(1_000_000);

        let mut context = ExtendedContext::new(airdrop, version, "escrow settle payment");

        context.deposit(deposit).unwrap();

        for (tip, _) in &meta::TIP_ACCOUNTS {
            context.settle(*tip, 1, 1, settle.into()).unwrap();

            let tip_account = context.svm.get_account(&tip).unwrap();

            assert_eq!(tip_account.lamports, settle.lamports())
        }

        // Reject foreign tip accounts
        assert!(context.settle(context.tip_account_trust_me_bro, 1, 1, settle.into()).is_err());
        assert!(context.svm.get_account(&context.tip_account_trust_me_bro).is_none());

        context.report();
    }
}
