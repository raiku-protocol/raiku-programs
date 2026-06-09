use litesvm::LiteSVM;
use pinocchio::Address;
use raiku_programs_meta as meta;
use raiku_types::currency::*;
use solana_instruction::AccountMeta;
use solana_keypair::Keypair;
use solana_signer::Signer;
use solana_transaction::Transaction;

pub fn test_versions<C: TestCase>() {
    let mut anchor = Context::new(Version::Anchor, C::LABEL);
    C::run(&mut anchor);

    let mut pinocchio = Context::new(Version::Pinocchio, C::LABEL);
    C::run(&mut pinocchio);

    anchor.report();
    pinocchio.report();
}

#[derive(Clone, Copy, Debug)]
pub enum Version {
    Anchor,
    Pinocchio,
}

impl Version {
    pub fn program(self) -> &'static str {
        match self {
            Self::Anchor => "../../target/deploy/escrow_contract.so",
            Self::Pinocchio => "../../target/sbpf-solana-solana/release/escrow.so",
        }
    }
}

pub struct Context {
    pub svm: LiteSVM,
    pub version: Version,

    label: &'static str,
    cus_total: u64,
}

pub trait TestCase {
    const LABEL: &str;
    fn run(c: &mut Context);
}

impl Context {
    pub const AIRDROP: Lamports = lamports(1_000_000_000);

    pub fn new(version: Version, label: &'static str) -> Self {
        let mut svm = LiteSVM::new();

        svm.add_program_from_file(meta::escrow_contract::PROGRAM_ID, version.program()).unwrap();

        Context { svm, version, label, cus_total: 0 }
    }

    pub fn initialized_account(&mut self) -> Keypair {
        let alice = Keypair::new();
        self.svm.airdrop(&alice.pubkey(), Self::AIRDROP.lamports()).unwrap();

        alice
    }

    pub fn empty_account(&mut self) -> Keypair {
        Keypair::new()
    }

    /// Simplified transaction wrapper
    ///
    /// Assumes one `signer` that is also first account and payer
    ///
    /// Always expires blockhash
    pub fn transact(
        &mut self,
        program_id: Address,
        signer: &Keypair,
        instructions: &[&dyn crate::SolanaInstruction],
        accounts_rw: &[Address],
        accounts_ro: &[Address],
    ) -> Result<(), ()> {
        let mut accounts = Vec::with_capacity(accounts_rw.len() + accounts_ro.len() + 1);
        accounts.push(AccountMeta::new(signer.pubkey(), true));
        accounts.extend(accounts_rw.iter().map(|adr| AccountMeta::new(*adr, false)));
        accounts.extend(accounts_ro.iter().map(|adr| AccountMeta::new_readonly(*adr, false)));

        let mut sol_instructions = Vec::with_capacity(instructions.len());

        for i in instructions {
            sol_instructions.push(i.as_instruction(program_id, accounts.clone()))
        }

        let res = self.transact_inner(Transaction::new_signed_with_payer(
            &sol_instructions,
            Some(&signer.pubkey()),
            &[signer],
            self.svm.latest_blockhash(),
        ));

        self.svm.expire_blockhash();

        res
    }

    fn transact_inner(&mut self, tx: Transaction) -> Result<(), ()> {
        match self.svm.send_transaction(tx) {
            Ok(meta) => {
                // println!("ok\n{meta:?}");
                self.cus_total += meta.compute_units_consumed;
            }
            Err(_e) => {
                // println!("{e:?}");
                return Err(());
            }
        };
        self.svm.expire_blockhash();
        Ok(())
    }

    pub fn report(&self) {
        println!("{} {:?} - {} cus", self.label, self.version, self.cus_total)
    }
}
