use litesvm::LiteSVM;
use pinocchio::Address;
use raiku_programs_meta as meta;
use raiku_types::currency::*;
use solana_instruction::AccountMeta;
use solana_keypair::Keypair;
use solana_signer::Signer;
use solana_sysvar::{clock::Clock, epoch_schedule::EpochSchedule};
use solana_transaction::{Transaction, TransactionError};

pub fn test_versions<C: TestCase>() {
    let mut anchor = Context::new(Version::Anchor, C::LABEL);
    C::run(&mut anchor);

    let mut pinocchio = Context::new(Version::Pinocchio, C::LABEL);
    C::run(&mut pinocchio);

    anchor.report();
    pinocchio.report();
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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

    pub fn id(self) -> solana_pubkey::Pubkey {
        match self {
            Self::Anchor => meta::escrow_contract::PROGRAM_ID,
            Self::Pinocchio => meta::ESCROW_PROGRAM_V3_ID,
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

        svm.set_sysvar(&EpochSchedule::default());

        svm.add_program_from_file(version.id(), version.program()).unwrap();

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

    pub fn epoch(&self) -> u64 {
        self.svm.get_sysvar::<Clock>().epoch
    }

    pub fn advance_epoch(&mut self) {
        let schedule = EpochSchedule::default();

        let mut c = self.svm.get_sysvar::<Clock>();
        c.epoch += 1;
        c.slot = schedule.get_first_slot_in_epoch(c.epoch);
        self.svm.set_sysvar(&c);
    }

    pub fn advance_slots(&mut self, n: u64) {
        let mut c = self.svm.get_sysvar::<Clock>();
        c.slot += n;
        self.svm.set_sysvar(&c);
    }

    /// Simplified transaction wrapper
    ///
    /// `signers[0]` is the lead signer and first account; further signers are
    /// appended as writable signer accounts after `accounts_ro`. `payer` is
    /// the fee payer and must be one of `signers`.
    ///
    /// Always expires blockhash
    pub fn transact(
        &mut self,
        program_id: Address,
        payer: &Keypair,
        signers: &[&Keypair],
        instructions: &[&dyn crate::SolanaInstruction],
        accounts_rw: &[Address],
        accounts_ro: &[Address],
    ) -> Result<(), TransactionError> {
        let mut accounts =
            Vec::with_capacity(signers.len() + accounts_rw.len() + accounts_ro.len());
        accounts.push(AccountMeta::new(signers[0].pubkey(), true));
        accounts.extend(accounts_rw.iter().map(|adr| AccountMeta::new(*adr, false)));
        accounts.extend(accounts_ro.iter().map(|adr| AccountMeta::new_readonly(*adr, false)));
        accounts.extend(signers[1..].iter().map(|kp| AccountMeta::new(kp.pubkey(), true)));

        let mut sol_instructions = Vec::with_capacity(instructions.len());

        for i in instructions {
            sol_instructions.push(i.as_instruction(program_id, accounts.clone()))
        }

        let tx = Transaction::new_signed_with_payer(
            &sol_instructions,
            Some(&payer.pubkey()),
            signers,
            self.svm.latest_blockhash(),
        );

        match self.svm.send_transaction(tx) {
            Ok(meta) => {
                self.cus_total += meta.compute_units_consumed;
                self.svm.expire_blockhash();
                Ok(())
            }
            Err(e) => {
                self.cus_total += e.meta.compute_units_consumed;
                self.svm.expire_blockhash();
                Err(e.err)
            }
        }
    }

    pub fn report(&self) {
        println!("{} {:?} - {} cus", self.label, self.version, self.cus_total)
    }
}
