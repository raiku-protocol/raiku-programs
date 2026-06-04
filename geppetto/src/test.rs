use litesvm::LiteSVM;
use raiku_programs_meta as meta;
use raiku_types::currency::*;
use solana_keypair::Keypair;
use solana_signer::Signer;
use solana_transaction::Transaction;

pub fn test_versions<C: TestCase>() {
    C::run(Context::new(Version::Anchor, C::LABEL));
    C::run(Context::new(Version::Pinocchio, C::LABEL));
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
    fn run(c: Context);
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

    pub fn transact(&mut self, tx: Transaction) -> Result<(), ()> {
        match self.svm.send_transaction(tx) {
            Ok(meta) => {
                self.cus_total += meta.compute_units_consumed;
            }
            Err(e) => {
                println!("error! {e:?}");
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
