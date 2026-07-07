use serde_json;
use solana_pubkey::Pubkey;

trait ValueExt {
    fn get_str(&self, pattern: &str) -> &str;
    fn get_array(&self, pattern: &str) -> &[serde_json::Value];
}

impl ValueExt for serde_json::Value {
    fn get_str(&self, pattern: &str) -> &str {
        self.pointer(pattern).unwrap().as_str().unwrap()
    }

    fn get_array(&self, pattern: &str) -> &[serde_json::Value] {
        self.pointer(pattern).unwrap().as_array().unwrap()
    }
}

fn module_from_description(desc: &serde_json::Value, output: &mut String) {
    let name = desc.get_str("/name");
    let discriminator = desc.get_array("/discriminator");

    output.push_str(&format!("    pub mod {name} {{\n"));
    output.push_str(&format!("      pub const DISCRIMINATOR: [u8; 8] = ["));

    for (i, byte) in discriminator.into_iter().enumerate() {
        if i > 0 {
            output.push_str(", ");
        }
        output.push_str(&format!("{}", byte.as_number().unwrap()));
    }
    output.push_str("];\n");
    output.push_str("    }\n");
}

/// Emit a `pub mod errors { pub enum ErrorCode { ... } }` mirror of the IDL
/// `errors` section. Explicit `#[repr(u32)]` discriminants pin each variant
/// to its on-chain code so off-chain consumers can match on `ErrorCode::X
/// as u32` against `InstructionError::Custom(code)` without hardcoding
/// numbers that could shift if the on-chain enum is reordered.
fn errors_from_idl(errors: &[serde_json::Value], output: &mut String) {
    output.push_str("  pub mod errors {\n");
    output.push_str("    #[repr(u32)]\n");
    output.push_str("    #[derive(Debug, Clone, Copy, PartialEq, Eq)]\n");
    output.push_str("    pub enum ErrorCode {\n");
    for e in errors {
        let name = e.get_str("/name");
        let code = e.pointer("/code").unwrap().as_u64().unwrap();
        if let Some(msg) = e.pointer("/msg").and_then(|m| m.as_str()) {
            output.push_str(&format!("      /// {msg}\n"));
        }
        output.push_str(&format!("      {name} = {code},\n"));
    }
    output.push_str("    }\n");
    output.push_str("  }\n");
}

fn process_idl(idl: &[u8], output: &mut String) {
    let val: serde_json::Value = serde_json::from_slice(idl).unwrap();

    let name = val.get_str("/metadata/name");
    let addr = val.get_str("/address");

    output.push_str(&format!("pub mod {name} {{\n"));
    output.push_str(&format!(
        "  pub const PROGRAM_ID: solana_pubkey::Pubkey = solana_pubkey::pubkey!({addr:?});\n"
    ));

    output.push_str(&format!("  pub mod instructions {{\n"));
    for instruction in val.get_array("/instructions") {
        module_from_description(instruction, output);
    }
    output.push_str("  }\n");

    output.push_str(&format!("  pub mod accounts {{\n"));
    for account in val.get_array("/accounts") {
        module_from_description(account, output);
    }
    output.push_str("  }\n");

    if let Some(errors) = val.pointer("/errors").and_then(|e| e.as_array()) {
        errors_from_idl(errors, output);
    }

    output.push_str("}\n");
}

fn idl_metadata() {
    let mut out = String::new();

    out.push_str("#![allow(non_snake_case)]\n");

    let rel_idl_path = "../idl";

    println!("cargo::rerun-if-changed={rel_idl_path}");

    let mut idl_paths = std::fs::read_dir(rel_idl_path)
        .unwrap()
        .map(|res| res.map(|e| e.path()))
        .collect::<Result<Vec<_>, std::io::Error>>()
        .unwrap();
    // Sort so the generated file is deterministic across filesystems —
    // `read_dir` returns entries in OS-dependent order.
    idl_paths.sort();

    for idl in idl_paths {
        let idl = idl.to_str().unwrap();
        println!("cargo::rerun-if-changed={idl}");
        process_idl(&std::fs::read(idl).unwrap(), &mut out);
    }

    std::fs::write("src/idl_metadata.rs", format!("{}", out)).unwrap();
}

fn seeded_account(name: &str, seed: &[u8], program_id: &Pubkey, out: &mut String) {
    let (key, bump) = Pubkey::find_program_address(&[seed], program_id);

    out.push_str(&format!("pub const {name}: (solana_pubkey::Pubkey, u8) = \n"));
    out.push_str(&format!("  (solana_pubkey::pubkey!(\"{key}\"), {bump});\n"));
}

fn accounts() {
    const N_ACCOUNTS: usize = 8;

    let tip_payment_idl: serde_json::Value =
        serde_json::from_slice(include_bytes!("../idl/tip_payment.json")).unwrap();
    let tip_payment_program_id = Pubkey::from_str_const(tip_payment_idl.get_str("/address"));

    let tip_distribution_idl: serde_json::Value =
        serde_json::from_slice(include_bytes!("../idl/tip_distribution.json")).unwrap();
    let tip_distribution_program_id =
        Pubkey::from_str_const(tip_distribution_idl.get_str("/address"));

    let escrow_idl: serde_json::Value =
        serde_json::from_slice(include_bytes!("../idl/escrow_contract.json")).unwrap();
    let escrow_program_id = Pubkey::from_str_const(escrow_idl.get_str("/address"));

    let mut out = String::new();

    // TIP PAYMENT ACCOUNTS

    out.push_str(&format!(
        "pub const TIP_ACCOUNTS: [(solana_pubkey::Pubkey, u8); {N_ACCOUNTS}] = [\n"
    ));

    for i in 0..N_ACCOUNTS {
        let seed = format!("TIP_ACCOUNT_{}", i);
        let (key, bump) = Pubkey::find_program_address(&[seed.as_bytes()], &tip_payment_program_id);
        out.push_str(&format!("  (solana_pubkey::pubkey!(\"{key}\"), {bump}),\n"));
    }

    out.push_str("];\n");

    // RAIKU FEE ACCOUNTS
    //
    // Escrow-owned PDAs that collect the per-settlement fee repaid to the
    // marketplace fee payer. Spread over `N_ACCOUNTS` like `TIP_ACCOUNTS` so
    // the winner payment txs landing in the same target slot don't all
    // write-lock a single account and serialize.

    out.push_str(&format!(
        "pub const RAIKU_FEE_ACCOUNTS: [(solana_pubkey::Pubkey, u8); {N_ACCOUNTS}] = [\n"
    ));

    for i in 0..N_ACCOUNTS {
        let seed = format!("raiku-fee-{}", i);
        let (key, bump) = Pubkey::find_program_address(&[seed.as_bytes()], &escrow_program_id);
        out.push_str(&format!("  (solana_pubkey::pubkey!(\"{key}\"), {bump}),\n"));
    }

    out.push_str("];\n");

    seeded_account(
        "TIP_PAYMENT_CONFIG_ACCOUNT",
        b"CONFIG_ACCOUNT",
        &tip_payment_program_id,
        &mut out,
    );

    // TIP DISTRIBUTION ACCOUNTS

    seeded_account(
        "TIP_DISTRIBUTION_CONFIG_ACCOUNT",
        b"CONFIG_ACCOUNT",
        &tip_distribution_program_id,
        &mut out,
    );
    seeded_account(
        "TIP_DISTRIBUTION_ACCOUNT",
        b"TIP_DISTRIBUTION_ACCOUNT",
        &tip_distribution_program_id,
        &mut out,
    );
    seeded_account(
        "TIP_DISTRIBUTION_CLAIM_STATUS_ACCOUNT",
        b"CLAIM_STATUS",
        &tip_distribution_program_id,
        &mut out,
    );

    std::fs::write("src/accounts.rs", format!("{}", out)).unwrap();
}

fn main() {
    idl_metadata();
    accounts();
}
