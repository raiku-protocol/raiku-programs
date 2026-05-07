#[cfg(test)]
mod test {
    use std::collections::HashMap;

    use mollusk_svm::{program::keyed_account_for_system_program, Mollusk, MolluskContext};
    pub use raiku_programs_meta as meta;
    use raiku_types::currency::{lamports, Lamports, MicroLamports};
    use solana_sdk::{
        account::Account,
        instruction::{AccountMeta, Instruction},
        pubkey::Pubkey,
    };

    type Ctx = HashMap<Pubkey, Account>;

    struct ExtendedContext {
        context: MolluskContext<Ctx>,
        alice: Pubkey,
        vault: Pubkey,
        // Tip account with 2x return on your SOL
        tip_account_trust_me_bro: Pubkey,
        meta: Vec<AccountMeta>,
    }

    impl ExtendedContext {
        fn new(airdrop: Lamports) -> Self {
            let alice = Pubkey::new_unique();
            let tip_2x = Pubkey::new_unique();
            let vault = Pubkey::find_program_address(
                &[b"user-vault", alice.as_ref()],
                &meta::escrow_contract::PROGRAM_ID,
            )
            .0;

            let mollusk = Mollusk::new(&meta::escrow_contract::PROGRAM_ID, "escrow_contract");

            let context = mollusk.with_context(std::collections::HashMap::from_iter([
                (alice, Account::new(airdrop.lamports(), 0, &solana_system_program::id())),
                (vault, Account::default()),
                (tip_2x, Account::default()),
                keyed_account_for_system_program(),
            ]));

            let meta = vec![
                AccountMeta::new(alice, true),
                AccountMeta::new(vault, false),
                AccountMeta::new_readonly(solana_system_program::id(), false),
            ];

            ExtendedContext { context, alice, vault, meta, tip_account_trust_me_bro: tip_2x }
        }

        fn deposit(&self, amount: Lamports) {
            let mut bytes = Vec::from(meta::escrow_contract::instructions::deposit::DISCRIMINATOR);
            bytes.extend_from_slice(&amount.lamports().to_le_bytes());

            self.context.process_instruction(&Instruction::new_with_bytes(
                meta::escrow_contract::PROGRAM_ID,
                &bytes,
                self.meta.clone(),
            ));
        }

        fn settle(&self, tip_account: Pubkey, slot: u64, nonce: u64, amount: MicroLamports) {
            let mut bytes =
                Vec::from(meta::escrow_contract::instructions::settle_payment::DISCRIMINATOR);

            bytes.extend_from_slice(&slot.to_le_bytes());
            bytes.extend_from_slice(&nonce.to_le_bytes());

            let amount_lamports = amount.to_lamports_ceil().lamports();
            bytes.extend_from_slice(&amount_lamports.to_le_bytes());

            let mut meta = self.meta.clone();
            meta.insert(2, AccountMeta::new(tip_account, false));

            println!("HERE");

            self.context.process_instruction(&Instruction::new_with_bytes(
                meta::escrow_contract::PROGRAM_ID,
                &bytes,
                meta,
            ));
        }

        fn with_account_store<R, F: FnOnce(&Ctx) -> R>(&self, f: F) -> R {
            f(&*self.context.account_store.borrow())
        }
    }

    #[test]
    fn test_deposit() {
        let airdrop = lamports(1_000_000_000);
        let deposit = lamports(100_000_000);

        let context = ExtendedContext::new(airdrop);

        context.with_account_store(|store| {
            let account = store.get(&context.alice).unwrap();
            assert_eq!(account.lamports, airdrop.lamports());
        });

        context.deposit(deposit);

        context.with_account_store(|store| {
            let account = store.get(&context.alice).unwrap();
            let transfered = airdrop.lamports() - account.lamports;

            let vault_account = store.get(&context.vault).unwrap();

            assert_eq!(vault_account.lamports, transfered);
        })
    }

    #[test]
    fn settle_payment() {
        let airdrop = lamports(1_000_000_000);
        let deposit = lamports(100_000_000);
        let settle = lamports(100_000);

        let context = ExtendedContext::new(airdrop);

        context.deposit(deposit);

        for (tip, _) in &meta::TIP_ACCOUNTS {
            context.settle(*tip, 1, 1, settle.into());

            context.with_account_store(|store| {
                let tip_account = store.get(tip).unwrap();
                assert_eq!(tip_account.lamports, settle.lamports())
            })
        }

        // Reject foreign tip accounts
        context.settle(context.tip_account_trust_me_bro, 1, 1, settle.into());
        context.with_account_store(|store| {
            let tip_account = store.get(&context.tip_account_trust_me_bro).unwrap();
            assert_eq!(tip_account.lamports, 0)
        })
    }
}
