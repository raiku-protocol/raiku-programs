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

    output.push_str("}\n");
}

fn idl_metadata() {
    let mut out = String::new();

    out.push_str("#![allow(non_snake_case)]\n");

    let rel_idl_path = "../idl";

    println!("cargo::rerun-if-changed={rel_idl_path}");

    for idl in std::fs::read_dir(rel_idl_path)
        .unwrap()
        .map(|res| res.map(|e| e.path()))
        .collect::<Result<Vec<_>, std::io::Error>>()
        .unwrap()
    {
        let idl = idl.to_str().unwrap();
        println!("cargo::rerun-if-changed={idl}");
        process_idl(&std::fs::read(idl).unwrap(), &mut out);
    }

    std::fs::write("src/idl_metadata.rs", format!("{}", out)).unwrap();
}

fn tip_accounts() {
    const N_ACCOUNTS: usize = 8;

    let mut out = String::new();
    let tp_idl: serde_json::Value =
        serde_json::from_slice(include_bytes!("../idl/tip_payment.json")).unwrap();

    let tp_program_id = Pubkey::from_str_const(tp_idl.get_str("/address"));

    let mut seeds = vec![];
    let mut keys = vec![];

    for i in 0..N_ACCOUNTS {
        let seed = format!("TIP_ACCOUNT_{}", i);
        keys.push(Pubkey::find_program_address(&[seed.as_bytes()], &tp_program_id));
        seeds.push(seed);
    }

    out.push_str(&format!("pub const TIP_ACCOUNT_SEEDS: [&[u8]; {N_ACCOUNTS}] = [\n"));

    for seed in seeds {
        out.push_str("  b\"");
        out.push_str(&seed);
        out.push_str("\",\n");
    }
    out.push_str("];\n");

    out.push_str(&format!(
        "pub const TIP_ACCOUNTS: [(solana_pubkey::Pubkey, u8); {N_ACCOUNTS}] = [\n"
    ));

    for (key, bump) in &keys {
        out.push_str(&format!("  (solana_pubkey::pubkey!(\"{key}\"), {bump}),\n"));
    }
    out.push_str("];\n");

    std::fs::write("src/tip_accounts.rs", format!("{}", out)).unwrap();
}

fn main() {
    idl_metadata();
    tip_accounts();
}
